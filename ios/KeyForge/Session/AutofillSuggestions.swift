import Foundation
#if canImport(AuthenticationServices)
import AuthenticationServices
#endif

/// Ce qu'iOS propose au-dessus du clavier : des sites et des noms, jamais un secret.
protocol SuggestionList: Sendable {
    /// Remplace toutes les suggestions, si KeyForge est activé comme fournisseur.
    func replace(with identities: [AutofillIdentity])
    func clear()
}

struct SystemSuggestions: SuggestionList {
    func replace(with identities: [AutofillIdentity]) {
        #if canImport(AuthenticationServices)
        let suggestions = identities.compactMap(Self.suggestion)
        let store = ASCredentialIdentityStore.shared
        store.getState { state in
            guard state.isEnabled else { return }
            store.replaceCredentialIdentities(suggestions, completion: nil)
        }
        #endif
    }

    /// Le même, mais ne revient qu'une fois iOS à jour : l'extension disparaît dès sa réponse donnée.
    @Sendable
    func replaceAndWait(with identities: [AutofillIdentity]) async {
        #if canImport(AuthenticationServices)
        let store = ASCredentialIdentityStore.shared
        let isEnabled = await withCheckedContinuation { continuation in
            store.getState { continuation.resume(returning: $0.isEnabled) }
        }
        guard isEnabled else { return }
        try? await store.replaceCredentialIdentities(identities.compactMap(Self.suggestion))
        #endif
    }

    func clear() {
        #if canImport(AuthenticationServices)
        let store = ASCredentialIdentityStore.shared
        store.getState { state in
            guard state.isEnabled else { return }
            store.removeAllCredentialIdentities(nil)
        }
        #endif
    }

    #if canImport(AuthenticationServices)
    private static func suggestion(_ identity: AutofillIdentity) -> (any ASCredentialIdentity)? {
        let record = identity.item.uuidString
        let service = ASCredentialServiceIdentifier(identifier: identity.service, type: .domain)
        switch identity.kind {
        case .password:
            return ASPasswordCredentialIdentity(
                serviceIdentifier: service, user: identity.user, recordIdentifier: record
            )
        case .code:
            // Les codes de validation au-dessus du clavier datent d'iOS 18.
            guard #available(iOS 18.0, *) else { return nil }
            return ASOneTimeCodeCredentialIdentity(
                serviceIdentifier: service, label: identity.user, recordIdentifier: record
            )
        case .passkey(let credentialID, let userHandle):
            return ASPasskeyCredentialIdentity(
                relyingPartyIdentifier: identity.service, userName: identity.user,
                credentialID: credentialID, userHandle: userHandle.value, recordIdentifier: record
            )
        }
    }
    #endif
}
