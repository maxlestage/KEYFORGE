import AuthenticationServices
import SwiftUI

/// L'extension de remplissage automatique : iOS l'appelle quand un champ d'identifiant, de mot de
/// passe ou de code de validation demande KeyForge, ou quand un site propose une passkey (Safari, les
/// apps, la barre au-dessus du clavier).
///
/// Ce contrôleur traduit les demandes d'iOS et lui rend les réponses ; `AutoFillModel` fait le reste.
/// Il ne répond jamais sans que le propriétaire soit là.
final class CredentialProviderViewController: ASCredentialProviderViewController {
    private let model = AutoFillModel()

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = UIColor(Color.ink)
        model.onAnswer = { [weak self] in self?.complete($0) }

        let host = UIHostingController(rootView: AutoFillRootView(model: model))
        host.view.backgroundColor = .clear
        addChild(host)
        host.view.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(host.view)
        NSLayoutConstraint.activate([
            host.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            host.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            host.view.topAnchor.constraint(equalTo: view.topAnchor),
            host.view.bottomAnchor.constraint(equalTo: view.bottomAnchor),
        ])
        host.didMove(toParent: self)

        let moments: [(Notification.Name, AutoFillModel.Host)] = [
            (.NSExtensionHostWillResignActive, .inactive), (.NSExtensionHostDidEnterBackground, .background),
            (.NSExtensionHostDidBecomeActive, .active),
        ]
        for (name, host) in moments {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.model.hostBecame(host) }
            }
        }
    }

    override func viewDidDisappear(_ animated: Bool) {
        super.viewDidDisappear(animated)
        model.close()
    }

    // MARK: Remplir

    /// La liste des identifiants, ceux du site en tête.
    override func prepareCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        model.start(.list(place(serviceIdentifiers), nil))
    }

    /// La même, quand le site accepte aussi une passkey.
    override func prepareCredentialList(
        for serviceIdentifiers: [ASCredentialServiceIdentifier],
        requestParameters: ASPasskeyCredentialRequestParameters
    ) {
        model.start(.list(place(serviceIdentifiers), PasskeyDemand(
            relyingParty: requestParameters.relyingPartyIdentifier,
            clientDataHash: requestParameters.clientDataHash,
            allowed: requestParameters.allowedCredentials,
            requiresVerification: requestParameters.userVerificationPreference == .required
        )))
    }

    /// Les codes de validation, ceux du site en tête (iOS 18 et plus récent).
    @available(iOS 18.0, *)
    override func prepareOneTimeCodeCredentialList(for serviceIdentifiers: [ASCredentialServiceIdentifier]) {
        model.start(.codes(place(serviceIdentifiers)))
    }

    /// Jamais sans le propriétaire, pour un mot de passe comme pour une passkey : iOS ouvre alors
    /// l'interface ci-dessous.
    override func provideCredentialWithoutUserInteraction(for credentialRequest: any ASCredentialRequest) {
        cancel(.userInteractionRequired)
    }

    /// Une entrée précise, touchée au-dessus du clavier ou dans la feuille de connexion d'iOS.
    override func prepareInterfaceToProvideCredential(for credentialRequest: any ASCredentialRequest) {
        let identity = credentialRequest.credentialIdentity
        if let request = credentialRequest as? ASPasskeyCredentialRequest,
           let passkey = identity as? ASPasskeyCredentialIdentity {
            model.start(.signIn(passkey.credentialID, PasskeyDemand(
                relyingParty: passkey.relyingPartyIdentifier,
                clientDataHash: request.clientDataHash,
                requiresVerification: request.userVerificationPreference == .required
            )))
            return
        }
        let place = place([identity.serviceIdentifier])
        if #available(iOS 18.0, *), credentialRequest.type == .oneTimeCode {
            model.start(.singleCode(identity.recordIdentifier, place))
        } else {
            model.start(.single(identity.recordIdentifier, place))
        }
    }

    // MARK: Créer une passkey

    override func prepareInterface(forPasskeyRegistration registrationRequest: any ASCredentialRequest) {
        guard let request = registrationRequest as? ASPasskeyCredentialRequest,
              let identity = request.credentialIdentity as? ASPasskeyCredentialIdentity
        else { return cancel(.failed) }
        var excluded: [Data] = []
        if #available(iOS 18.0, *) {
            excluded = (request.excludedCredentials ?? []).map(\.credentialID)
        }
        model.start(.create(PasskeyCreation(
            request: PasskeyRequest(
                relyingParty: identity.relyingPartyIdentifier, username: identity.userName,
                userHandle: identity.userHandle, algorithms: request.supportedAlgorithms.map { Int64($0.rawValue) },
                excluded: excluded
            ),
            clientDataHash: request.clientDataHash,
            requiresVerification: request.userVerificationPreference == .required
        )))
    }

    // MARK: Insérer, configurer

    /// « Remplissage automatique → Mots de passe » dans n'importe quel champ : insérer un secret forgé
    /// par KeyForge, ou ce que l'utilisateur prend dans son coffre (iOS 18 et plus récent).
    @available(iOS 18.0, *)
    override func prepareInterfaceForUserChoosingTextToInsert() {
        model.start(.insertText)
    }

    /// KeyForge vient d'être activé dans les Réglages : les suggestions sont préparées.
    override func prepareInterfaceForExtensionConfiguration() {
        model.start(.configuration)
    }

    // MARK: Enregistrer (iOS 26.2 et plus récent)

    #if compiler(>=6.2.3)
    /// Après une inscription ou un changement de mot de passe, iOS propose d'enregistrer l'identifiant
    /// dans KeyForge. Sans interface quand c'est possible ; sinon iOS ouvre la confirmation ci-dessous.
    @available(iOS 26.2, *)
    override func performWithoutUserInteractionIfPossible(savePasswordRequest: ASSavePasswordRequest) {
        let event = savePasswordRequest.event
        let request = saveRequest(savePasswordRequest)
        Task {
            if await model.saveSilently(request, mayReplace: event == .userInitiated) {
                extensionContext.completeSavePasswordRequest(completionHandler: nil)
            } else {
                // Un mot de passe proposé, dans un formulaire pas encore validé : pas d'interface
                // maintenant, iOS redemande l'enregistrement quand il l'est.
                cancel(event == .generatedPasswordFilled ? .failed : .userInteractionRequired)
            }
        }
    }

    @available(iOS 26.2, *)
    override func prepareInterface(for savePasswordRequest: ASSavePasswordRequest) {
        model.start(.save(saveRequest(savePasswordRequest), place([savePasswordRequest.serviceIdentifier])))
    }

    @available(iOS 26.2, *)
    private func saveRequest(_ request: ASSavePasswordRequest) -> SaveRequest {
        let place = place([request.serviceIdentifier])
        return SaveRequest(
            service: place.sites.first ?? "", username: request.credential.user,
            password: SecretString(request.credential.password), title: request.title ?? place.app
        )
    }
    #endif

    /// Les domaines et adresses seulement. L'identifiant d'une app ressemble à un nom de domaine, que
    /// n'importe qui peut acheter : il ne sert jamais à choisir un mot de passe.
    private func place(_ identifiers: [ASCredentialServiceIdentifier]) -> AutofillPlace {
        var place = AutofillPlace(
            sites: identifiers.filter { $0.type == .domain || $0.type == .URL }.map(\.identifier)
        )
        #if compiler(>=6.2.3)
        if #available(iOS 26.2, *), place.sites.isEmpty {
            place.app = identifiers.lazy.compactMap(\.displayName).first
        }
        #endif
        return place
    }

    // MARK: Réponses

    private func complete(_ answer: AutofillAnswer) {
        let context = extensionContext
        switch answer {
        case .password(let credential):
            context.completeRequest(
                withSelectedCredential: ASPasswordCredential(user: credential.user, password: credential.password.value),
                completionHandler: nil
            )
        case .code(let code):
            guard #available(iOS 18.0, *) else { return cancel(.failed) }
            context.completeOneTimeCodeRequest(using: ASOneTimeCodeCredential(code: code.value), completionHandler: nil)
        case .text(let text):
            guard #available(iOS 18.0, *) else { return cancel(.failed) }
            context.completeRequest(withTextToInsert: text.value, completionHandler: nil)
        case .signedIn(let assertion, let demand):
            context.completeAssertionRequest(
                using: ASPasskeyAssertionCredential(
                    userHandle: assertion.userHandle.value, relyingParty: demand.relyingParty,
                    signature: assertion.signature, clientDataHash: demand.clientDataHash,
                    authenticatorData: assertion.authenticatorData, credentialID: assertion.credentialId
                ),
                completionHandler: nil
            )
        case .created(let passkey, let creation):
            context.completeRegistrationRequest(
                using: ASPasskeyRegistrationCredential(
                    relyingParty: creation.request.relyingParty, clientDataHash: creation.clientDataHash,
                    credentialID: passkey.credentialId, attestationObject: passkey.attestationObject
                ),
                completionHandler: nil
            )
        case .saved:
            #if compiler(>=6.2.3)
            if #available(iOS 26.2, *) {
                return context.completeSavePasswordRequest(completionHandler: nil)
            }
            #endif
            cancel(.failed)
        case .configured:
            context.completeExtensionConfigurationRequest()
        case .cancelled:
            cancel(.userCanceled)
        case .alreadyKnown:
            guard #available(iOS 18.0, *) else { return cancel(.failed) }
            cancel(.matchedExcludedCredential)
        case .passkeyGone:
            cancel(.credentialIdentityNotFound)
        }
    }

    private func cancel(_ code: ASExtensionError.Code) {
        extensionContext.cancelRequest(withError: NSError(domain: ASExtensionErrorDomain, code: code.rawValue))
    }
}
