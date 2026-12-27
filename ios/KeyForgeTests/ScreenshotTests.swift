import SwiftUI
import UIKit
import XCTest
@testable import KeyForge

/// Les écrans, dessinés dans l'app pendant les tests et joints aux résultats : la CI les
/// publie (artefact « KeyForge-captures »), pour les regarder sans Mac ni appareil.
///
/// Sur l'iPhone, le clair est à la taille de texte ordinaire et le sombre à la plus grande des tailles
/// ordinaires, que beaucoup choisissent : chaque écran est vu aux deux.
///
/// Le coffre est vrai, ouvert sur un appareil simulé (`FakeDevice`), rempli de données inventées.
@MainActor
final class ScreenshotTests: XCTestCase {
    private nonisolated static let phone = CGSize(width: 402, height: 874)
    /// Une page entière, plus haute que l'écran.
    private nonisolated static let tall = CGSize(width: 402, height: 2_600)
    private nonisolated static let pad = CGSize(width: 1_032, height: 1_376)
    /// Un iPad couché.
    private nonisolated static let wide = CGSize(width: 1_376, height: 1_032)

    /// Ce que les écrans lisent dans leur environnement.
    private struct Stage {
        let vault: VaultStore
        let settings: AppSettings
        let generator: GeneratorModel

        @MainActor
        init(_ device: FakeDevice, reminders: any ReminderCenter = NoReminders()) {
            (vault, settings) = device.store(reminders: reminders)
            generator = GeneratorModel(settings: settings)
        }
    }

    /// Un écran à dessiner.
    private struct Shot {
        var name: String
        var screen: AnyView
        var size: CGSize
        var styles: [UIUserInterfaceStyle]
        var navigation: AppNavigation
    }

    /// `isLarge` : en très grand texte ; une seule apparence suffit.
    private func shot(
        _ name: String, _ screen: some View, size: CGSize = phone, isLarge: Bool = false,
        styles: [UIUserInterfaceStyle] = [.light, .dark], _ prepare: (AppNavigation) -> Void = { _ in }
    ) -> Shot {
        let navigation = AppNavigation()
        prepare(navigation)
        return Shot(
            name: isLarge ? name + "-grand" : name,
            screen: isLarge ? AnyView(screen.dynamicTypeSize(.accessibility3)) : AnyView(screen),
            size: size, styles: isLarge ? [.light] : styles, navigation: navigation
        )
    }

    // Rien ne bouge : une capture prise en cours d'apparition ne montrerait pas l'écran.
    override func setUp() async throws { Entrance.isImmediate = true }
    override func tearDown() async throws { Entrance.isImmediate = false }

    // MARK: Le coffre d'exemple

    private func openStage() async throws -> Stage {
        let stage = Stage(try FakeDevice(self))
        try await stage.vault.startNew()
        return stage
    }

    private func filledStage() async throws -> (Stage, SampleVault) {
        let stage = try await openStage()
        return (stage, try await SampleVault.fill(stage.vault, for: self))
    }

    // MARK: Navigation

    /// Les cinq onglets de l'iPhone, clair, sombre et en très grand texte.
    func testTabs() async throws {
        let (stage, _) = try await filledStage()
        let names: [(String, AppDestination)] = [
            ("onglet-accueil", .home), ("onglet-coffre", .vault), ("onglet-generer", .generator),
            ("onglet-outils", .tools), ("onglet-reglages", .settings),
        ]
        try await shoot(stage, names.map { name, destination in shot(name, MainShell()) { $0.destination = destination } })
        try await shoot(stage, names.map { name, destination in
            shot(name, MainShell(), isLarge: true) { $0.destination = destination }
        })
    }

    /// L'iPad : la barre latérale à côté de chaque écran, puis repliée dans une fenêtre étroite.
    func testPad() async throws {
        let (stage, sample) = try await filledStage()
        let destinations: [(String, AppDestination)] = [
            ("ipad-accueil", .home), ("ipad-coffre", .vault), ("ipad-generer", .generator), ("ipad-reglages", .settings),
            ("ipad-identites", .tool(.identities)), ("ipad-partage", .tool(.sharing)),
            ("ipad-developpeur", .tool(.developer)), ("ipad-recuperation", .tool(.recovery)), ("ipad-journal", .tool(.journal)),
        ]
        try await shoot(stage, destinations.enumerated().map { index, screen in
            // Une apparence par écran, en alternance.
            shot(screen.0, SidebarShell(), size: Self.wide, styles: index % 2 == 0 ? [.light] : [.dark]) {
                $0.destination = screen.1
            }
        })
        let narrow = CGSize(width: 700, height: 1_032), one = [UIUserInterfaceStyle.light]
        try await shoot(stage, [
            shot("ipad-etroit", SidebarShell(), size: narrow, styles: one) { $0.destination = .home },
            shot("ipad-identite", NavigationStack { IdentitiesView(opening: .identity(sample.identity)) }, size: Self.pad, styles: one),
            shot("ipad-contact", NavigationStack { SharingView(opening: .contact(sample.contact)) }, size: Self.pad, styles: one),
            shot("ipad-securite", NavigationStack { GuardView { _ in } }, size: Self.pad, styles: one),
        ])
    }

    // MARK: Les modules

    func testVaultModule() async throws {
        let (stage, sample) = try await filledStage()
        func page(_ name: String, _ title: String, isLarge: Bool = false) throws -> Shot {
            let id = try sample.item(title)
            return shot(name, NavigationStack { VaultDetailView(id: id) }, isLarge: isLarge)
        }
        let bank = try sample.item("Banque")
        let login = try await stage.vault.item(bank)
        try await shoot(stage, [
            page("fiche", "Banque"), page("fiche-carte", "Carte bleue"), page("fiche-cle-ssh", "Serveur"),
            page("fiche-codes-de-secours", "GitHub"), page("fiche-document", "Bail"),
            shot("fiche-secret", NavigationStack { VaultDetailView(id: sample.secret) }),
            shot("codes", VaultView()) { $0.vaultPath = [.codes] },
            shot("corbeille", VaultView()) { $0.vaultPath = [.list(.trashed)] },
            shot("coffres", VaultView()) { $0.vaultPath = [.vaults] },
            shot("coffre-neuf", VaultEditorView(edited: nil)),
            shot("editeur", LoginEditView(item: login) {}),
            shot("editeur-reglages", Form { Section { PasswordControls(options: .constant(PasswordOptions())) } }),
            shot("historique", ItemHistoryView(id: bank)),
            shot("ajouter-document", AddDocumentsView()),
            shot("code-a-ranger", OneTimeCodeSetupView(details: try readOtp(text: SampleVault.link))),
            page("fiche", "Banque", isLarge: true), page("fiche-codes-de-secours", "GitHub", isLarge: true),
            shot("codes", VaultView(), isLarge: true) { $0.vaultPath = [.codes] },
        ])
        try await shoot(stage, ContentDraft.kinds.map { shot("nouveau-\($0)", NewItemView(kind: $0), styles: [.light]) })
        func blocked(_ access: CameraAccess) -> some View {
            NoCameraView(access: access, unsupported: "Cet appareil ne peut pas scanner de QR code.", paste: {}) {
                Button {} label: { Label("Choisir une image", systemImage: "photo").wideLabel() }.buttonStyle(.bordered).tint(.ember)
            }
            .background(Color.ink)
        }
        let identity = NewItemView(kind: .secureNote, template: .identityDocument)
        try await shoot(stage, [
            shot("nouveau-piece-identite", identity, size: Self.tall),
            shot("nouveau-coordonnees", NewItemView(kind: .secureNote, template: .contactDetails)),
            shot("nouveau-compte-bancaire", NewItemView(kind: .secureNote, template: .bankAccount)),
            shot("qr-code-d-un-code", CodeQRView(link: SampleVault.link)),
            shot("scanner", QRScannerSheet { _ in }), shot("scanner-refuse", blocked(.refused)),
            shot("sauvegarder-la-selection", ChosenBackupView(selection: BackupSelection(items: [bank])), size: Self.tall),
            shot("nouveau-piece-identite", identity, size: Self.tall, isLarge: true),
            shot("qr-code-d-un-code", CodeQRView(link: SampleVault.link), isLarge: true),
            shot("scanner-refuse", blocked(.refused), isLarge: true),
        ])

        // Une clé sans QR code, avec les réglages que le site donne à côté.
        let settings = CodeSettings(algorithm: .sha256, digits: 8, period: "60"), key: SecretString = "JBSWY3DPEHPK3PXP"
        var code = try XCTUnwrap(ItemDraft(new: .otp))
        code.content = .otp(OtpDraft(text: key, settings: settings))
        let open = Form { Section { CodeSettingsGroup(settings: .constant(settings), key: key, isOpen: true) } }
            .scrollContentBackground(.hidden)
            .background(Color.ink)
        try await stage.vault.setFolder("Maison", of: [sample.item("Porte du garage")])
        try await stage.vault.setFolder("Travail", of: [sample.item("Serveur")])
        let labels = try await stage.vault.read { try $0.entryLabels() }
        let folder = try XCTUnwrap(labels.first)
        try await shoot(stage, [
            shot("nouveau-code-cle-seule", ItemEditorView(new: code) { _ in }),
            shot("reglages-du-code", open), shot("reglages-du-code", open, isLarge: true),
            shot("dossiers-et-etiquettes", VaultView()) { $0.vaultPath = [.labels] },
            shot("dossiers-et-etiquettes", VaultView(), isLarge: true) { $0.vaultPath = [.labels] },
            shot("renommer-un-dossier", RenameLabelView(label: folder, labels: labels)),
            shot("reunir-deux-dossiers", RenameLabelView(label: folder, labels: labels, name: "travail")),
        ])
    }

    func testGenerator() async throws {
        let stage = try await openStage()
        try await shoot(stage, [
            shot("analyse", NavigationStack { AnalyzerView() }),
            shot("profils", ProfileListView()),
        ])
        stage.generator.saveProfile(named: "Comptes de la banque")
        stage.generator.password.length = 32
        stage.generator.saveProfile(named: "Serveurs")
        try await shoot(stage, [
            shot("profils-les-miens", ProfileListView(), size: Self.tall),
            shot("profils-les-miens", ProfileListView(), size: Self.tall, isLarge: true),
        ])
        stage.generator.mode = .recoveryCodes
        try await shoot(stage, [shot("generer-secours", GeneratorView())])
        stage.generator.uuid.count = 4
        stage.generator.mode = .uuid
        try await shoot(stage, [shot("generer-uuid", GeneratorView(), size: Self.tall)])
        // Chaque mode montre son curseur.
        for info in secretModes() {
            stage.generator.mode = info.mode
            try await shoot(stage, [shot("options-\(info.mode)", ToolScroll { GeneratorOptionsCard() }, styles: [.light])])
        }
        stage.generator.mode = .template
        try await shoot(stage, [
            shot("generer-modele", GeneratorView()), shot("generer-modele", GeneratorView(), size: Self.tall, isLarge: true),
        ])
        stage.generator.template.isWritten = true
        try await shoot(stage, [shot("options-modele-ecrit", ToolScroll { GeneratorOptionsCard() }, styles: [.light])])
    }

    /// Développeur et Récupération.
    func testDeveloperAndRecovery() async throws {
        let (stage, sample) = try await filledStage()
        let project = sample.project, secret = sample.secret
        let summary = try await stage.vault.read { try $0.project(project) }
        let developer = try await stage.vault.read { try $0.developerSecret(secret) }
        let compare = CompareEnvironmentsView(project: summary, left: "test", right: "production")
        try await shoot(stage, [
            shot("developpeur", NavigationStack { DeveloperView() }),
            shot("projet", NavigationStack { ProjectView(id: project) }),
            shot("environnement", NavigationStack { EnvironmentView(project: project, name: "production") }),
            shot("comparer", NavigationStack { compare }),
            shot("secret", NavigationStack { DeveloperSecretView(id: secret) }),
            shot("ordre-des-environnements", EnvironmentOrderView(project: summary)),
            shot("rattacher-un-secret", SecretPlaceView(secret: developer)),
            shot("rattacher-une-cle", AttachSecretView(place: SecretPlace(project: project, environment: "test"))),
            shot("ordre-des-environnements", EnvironmentOrderView(project: summary), isLarge: true),
            shot("renouveler", RenewSecretView(id: secret, name: "API_KEY")),
            shot("nouveau-secret", AddSecretView(project: project, environment: "production"), size: Self.tall),
            shot("echeance-d-un-secret", SecretExpiryView(secret: developer)),
            shot("exporter-env", ExportDotenvView(project: project, environment: "production", count: 3)),
            shot("sauvegarder-un-projet", ChosenBackupView(selection: BackupSelection(projects: [project])), size: Self.tall),
            shot("contenu-avec-son-projet", BackupSelectionView(selection: .constant(BackupSelection(projects: [project]))), size: Self.tall),
            shot("recuperation", NavigationStack { RecoveryView() }),
            shot("sauvegardes-faites", NavigationStack { BackupHistoryView() }),
            shot("fichiers-joints", NavigationStack { DamagedFilesView() }),
            shot("sauvegarder", BackupView(mode: .exporting)),
            shot("restaurer", BackupView(mode: .importing)),
            shot("verifier", VerifyBackupView()),
            shot("importer", ImportItemsView()),
            shot("exporter-en-clair", PlaintextExportView()),
            shot("developpeur", NavigationStack { DeveloperView() }, isLarge: true),
            shot("secret", NavigationStack { DeveloperSecretView(id: secret) }, isLarge: true),
            shot("recuperation", NavigationStack { RecoveryView() }, isLarge: true),
        ])
    }

    /// Une opération longue, la question avant de remplacer un coffre, et les coffres mis de côté.
    func testLongWorkAndAsideVaults() async throws {
        let device = try FakeDevice(self), stage = Stage(device)
        try await stage.vault.startNew()
        _ = try await SampleVault.fill(stage.vault, for: self)
        // Ce coffre tombe en panne, un autre le remplace, puis son fichier se lit de nouveau.
        stage.vault.lock()
        await stage.vault.refresh()
        let healthy = try Data(contentsOf: device.folder.database)
        try Data(repeating: 7, count: 9_000).write(to: device.folder.database)
        _ = await stage.vault.unlock()
        let isOpen = await stage.vault.proceed(with: .startOver)
        XCTAssertTrue(isOpen)
        let id = try XCTUnwrap(device.folder.asideIDs().first)
        try healthy.write(to: device.folder.aside(id).appendingPathComponent(VaultFolder.databaseName))
        let contents = try await stage.vault.asideContents(id)
        XCTAssertFalse(contents.items.isEmpty)

        let progress = ToolScroll {
            ProgressBlock(
                title: "Sauvegarde en cours", step: OperationStep.writing.label, percent: 42,
                note: "Le fichier est écrit, puis relu en entier avant d'être rendu."
            ) {}
            .forgeCard()
            ProgressBlock(
                title: "Restauration en cours", step: OperationStep.verifying.label, percent: 80,
                note: "Tout est déjà restauré\u{A0}: arrêter la relecture ne défait rien.", stopTitle: "Arrêter la relecture"
            ) {}
            .forgeCard()
            ProgressBlock(
                title: "Ouverture de la sauvegarde", step: OperationStep.waiting.label, percent: nil,
                note: "Elle est lue et vérifiée en entier.", isStopping: true
            ) {}
            .forgeCard()
        }
        .background(ForgeBackground(intensity: 0.5))
        let offer = ToolScroll {
            SafeguardOffer(
                consequence: "Ce coffre revient à l'état de la sauvegarde. Ce qu'elle ne contient pas est effacé.", backUp: {}, skip: {}
            )
        }
        .background(ForgeBackground(intensity: 0.5))
        // « Remplacer » nomme ce qu'il efface.
        var changes = RestoreChanges(
            summary: RestoreSummary(created: 2, replaced: 1, deleted: 5, unchanged: 38, skipped: 1, conflicts: 0),
            deleted: contents.items.prefix(3).map { RecordRef(kind: .item, id: $0.id) },
            skipped: [SkippedRecord(kind: .item, id: UUID(), reason: .missingVault)], conflicts: [], missing: [], settings: true
        )
        changes.deleted += [RecordRef(kind: .vault, id: UUID()), RecordRef(kind: .contact, id: UUID())]
        let outlook = RestoreOutlook(changes: changes, deletedItems: Array(contents.items.prefix(3)))
        let restore = ToolScroll { RestoreOutlookView(outlook: outlook, isExpanded: true).forgeCard() }
            .background(ForgeBackground(intensity: 0.5))
        let aside = NavigationStack { AsideVaultsView() }
        try await shoot(stage, [
            shot("restaurer-remplacer", restore), shot("restaurer-remplacer", restore, isLarge: true),
            shot("avancement", progress), shot("garder-avant-de-remplacer", offer),
            shot("mis-de-cote", aside), shot("mis-de-cote-contenu", AsideContentsView(contents: contents)),
            shot("recuperation-mis-de-cote", NavigationStack { RecoveryView() }, size: Self.tall),
            shot("avancement", progress, size: Self.tall, isLarge: true),
            shot("garder-avant-de-remplacer", offer, isLarge: true),
            shot("mis-de-cote", aside, size: Self.tall, isLarge: true),
            shot("mis-de-cote-contenu", AsideContentsView(contents: contents), isLarge: true),
            shot("ipad-mis-de-cote", aside, size: Self.pad, styles: [.light]),
        ])
    }

    /// L'app réinstallée : la proposition, le compte rendu, et la copie parmi les coffres mis de côté.
    func testLeftCopies() async throws {
        let device = try FakeDevice(self)
        var stage = Stage(device)
        try await stage.vault.startNew()
        _ = try await SampleVault.fill(stage.vault, for: self)
        stage.vault.lock()
        await stage.vault.refresh()
        try device.reinstall()
        stage = Stage(device)
        stage.settings.onboardingDone = true
        try await stage.vault.startNew()
        let vault = stage.vault
        await eventually("proposé") { vault.leftCopy != nil }
        let copy = try XCTUnwrap(vault.leftCopy)
        let unknown = LeftCopy(id: UUID(), hasDatabase: true)
        let aside = NavigationStack { AsideVaultsView() }
        try await shoot(stage, [
            shot("identifiants-retrouves", LeftCopyView(copy: copy) {}),
            shot("identifiants-ancien-coffre", LeftCopyView(copy: unknown, laterTitle: "Annuler") {}, styles: [.light]),
            shot("mis-de-cote-reinstallation", aside),
            shot("identifiants-retrouves", LeftCopyView(copy: copy) {}, size: Self.tall, isLarge: true),
            shot("ipad-identifiants-retrouves", LeftCopyView(copy: copy) {}, size: Self.pad, styles: [.dark]),
        ])
        let report = try await vault.importCopy(copy.id)
        XCTAssertTrue(report.canErase)
        var mixed = report
        (mixed.updated, mixed.conflicts) = ([UUID(), UUID()], Array(report.created.prefix(1)))
        (mixed.unchanged, mixed.refused, mixed.unreadableDeposits) = (12, 1, 1)
        try await shoot(stage, [
            shot("identifiants-repris", CopyReportView(report: report) {}),
            shot("identifiants-repris-en-partie", CopyReportView(report: mixed) {}, size: Self.tall),
            shot("identifiants-repris-en-partie", CopyReportView(report: mixed) {}, size: Self.tall, isLarge: true),
        ])
    }

    func testIdentitiesAndSharing() async throws {
        let (stage, sample) = try await filledStage()
        let id = sample.contact
        let own = sample.identity
        let (contact, identity) = try await stage.vault.read { (try $0.contact(id: id), try $0.identity(id: own)) }
        func page(_ name: String, _ route: ControlRoute) -> Shot {
            shot(name, NavigationStack { ControlScreen(route: route) { _ in } })
        }
        try await shoot(stage, [
            shot("identites", NavigationStack { IdentitiesView() }),
            shot("passkeys", NavigationStack { IdentitiesView(opening: .passkeys) }),
            shot("cles-du-coffre", NavigationStack { IdentitiesView(opening: .vaultKeys) }),
            shot("cles-du-coffre", NavigationStack { IdentitiesView(opening: .vaultKeys) }, isLarge: true),
            page("identite", .identity(sample.identity)),
            shot("identite-renommer", RenameIdentityView(identity: identity)),
            shot("identite-creer", CreateIdentityView { _ in }),
            shot("partage", NavigationStack { SharingView() }),
            page("contact", .contact(id)),
            shot("mon-paquet", NavigationStack { CurrentIdentityPane(close: {}).toolScreen("Mon paquet de clés") }),
            shot("envoyer", SendEncryptedView(secret: "Tr0uv3-moi!", subject: "Banque")),
            shot("recevoir", NavigationStack { ReceivePane().toolScreen("Recevoir") }),
            shot("empreintes", CompareFingerprintView(contact: contact)),
            shot("partage", NavigationStack { SharingView() }, isLarge: true),
            shot("empreintes", CompareFingerprintView(contact: contact), isLarge: true),
        ])
    }

    /// Ce qu'une identité devient : son échéance, sa fin, ses contacts ; et la clé de signature d'un contact.
    func testIdentityLives() async throws {
        let (stage, sample) = try await filledStage()
        let vault = stage.vault, contact = sample.contact, ssh = sample.identity
        let folder = FileManager.default.temporaryDirectory
        let friend = try FakeDevice(self).store().0
        try await friend.startNew()
        let signature = try await friend.change(.none) {
            try $0.signText(id: $0.createIdentity(name: "Grace", kind: .signing), text: "D'accord")
        }
        // Une conversation, puis l'identité remplacée ; une seconde révoquée, une troisième expirée.
        let (old, new, revoked, expired) = try await vault.change(.none) { session in
            let old = try session.ensureIdentity().id
            _ = try session.seal(.text("Bonjour"), for: .contact(contact), delivery: .conversation, directory: folder)
            let new = try session.renewIdentity(id: old)
            let revoked = try session.createIdentity(name: "Vieux téléphone", kind: .brocolis)
            try session.revokeIdentity(id: revoked, reason: "Appareil perdu ou volé")
            try session.setIdentityExpiry(id: ssh, expiresAt: Date().addingTimeInterval(20 * 86_400))
            let expired = try session.createIdentity(name: "Marchés 2026", kind: .signing, expiresAt: Date().addingTimeInterval(1))
            return (old, new, revoked, expired)
        }
        try await Task.sleep(for: .seconds(1))
        let (verified, names) = try await vault.read { session in
            (try session.verifyText(text: "D'accord", signature: signature), try session.correspondents(of: old).toWarn)
        }
        try await vault.change(.none) {
            try $0.setContactSigningKey(id: contact, publicKey: verified.publicKey, comparedFingerprint: verified.fingerprint)
        }
        let (current, dated) = try await vault.read { (try $0.identity(id: new), try $0.identity(id: ssh)) }
        func page(_ name: String, _ id: UUID, isLarge: Bool = false) -> Shot {
            shot(name, NavigationStack { ControlScreen(route: .identity(id)) { _ in } }, size: Self.tall, isLarge: isLarge)
        }
        try await shoot(stage, [
            page("identite-remplacee", old), page("identite-revoquee", revoked), page("identite-expiree", expired),
            page("identite-neuve", new), page("identite-expiree", expired, isLarge: true),
            shot("identite-echeance", IdentityExpiryView(identity: dated)),
            shot("identite-revoquer", RevokeIdentityView(identity: current, toWarn: names)),
            shot("identite-creer-entiere", CreateIdentityView { _ in }, size: Self.tall),
            shot("importer-cle-de-signature", ImportSigningKeyView { _ in }),
            shot("garder-une-cle", KeepSigningKeyView(signature: verified) {}, size: Self.tall),
            shot("contact-avec-signature", NavigationStack { ControlScreen(route: .contact(contact)) { _ in } }, size: Self.tall),
            shot("conversations", NavigationStack { SharingView(opening: .sessions) }),
        ])
    }

    /// L'extension de remplissage : ce qu'iOS ouvre par-dessus Safari ou une app.
    func testAutoFillExtension() async throws {
        addTeardownBlock { UserDefaults.standard.removeObject(forKey: "forge.options") }
        let device = try FakeDevice(self), stage = Stage(device)
        try await stage.vault.startNew()
        _ = try await SampleVault.fill(stage.vault, for: self)
        stage.vault.lock()
        await stage.vault.refresh()
        let fake = FakeExtension(device), bank = AutofillPlace(sites: ["https://banque.example/connexion"])
        func model(_ request: AutoFillModel.Request) async -> AutoFillModel {
            let model = AutoFillModel(desk: fake.desk())
            model.start(request)
            await eventually("la demande aboutit") {
                model.phase == .answered || (model.phase != .unlocking && (model.phase != .locked || !fake.accepts))
            }
            return model
        }
        func screen(_ model: AutoFillModel) -> some View { AutoFillRootView(model: model) }

        let creation = PasskeyCreation(
            request: PasskeyRequest(
                relyingParty: "banque.example", username: "ada@example.com", userHandle: Data([1]), algorithms: [-7]
            ),
            clientDataHash: Data(repeating: 2, count: 32)
        )
        let created = await model(.create(creation))
        XCTAssertEqual(created.phase, .answered)
        let demand = PasskeyDemand(relyingParty: "banque.example", clientDataHash: Data(repeating: 3, count: 32))
        let list = await model(.list(bank, demand)), codes = await model(.codes(bank))
        XCTAssertEqual([list.passkeys.count, list.list.suggested.count, codes.list.suggested.count], [1, 1, 1])
        let unnamed = await model(.list(AutofillPlace(app: "Banque+"), nil))
        let nothing = await model(.list(bank, nil))
        nothing.search = "zzz"
        let fresh = await model(.save(SaveRequest(
            service: "nouveau.example", username: "ada@example.com", password: "Un-n0uveau!", title: nil
        ), AutofillPlace(sites: ["nouveau.example"])))
        let changed = await model(.save(SaveRequest(
            service: "banque.example", username: "ada@example.com", password: "Un-n0uveau!", title: nil
        ), bank))
        let forge = await model(.insertText), vault = await model(.insertFromVault)
        let ready = await model(.configuration)
        let covered = await model(.list(bank, demand))
        covered.hostBecame(.inactive)
        let trouble = await model(.signIn(Data([1, 2]), demand))
        XCTAssertEqual([list, codes, unnamed, nothing, fresh, changed, forge, vault, ready, covered].map(\.phase), Array(repeating: .ready, count: 10))
        guard case .failed = trouble.phase else { return XCTFail("\(trouble.phase)") }
        fake.accepts = false
        let locked = await model(.list(bank, nil)), passkey = await model(.create(creation))
        try await shoot(stage, [
            shot("extension-verrouillee", screen(locked)), shot("extension-creer-passkey", screen(passkey)),
            shot("extension-liste", screen(list)), shot("extension-codes", screen(codes)),
            shot("extension-app-sans-site", screen(unnamed)), shot("extension-aucun-resultat", screen(nothing), styles: [.light]),
            shot("extension-enregistrer", screen(fresh)), shot("extension-mettre-a-jour", screen(changed)),
            shot("extension-forger", screen(forge)), shot("extension-depuis-le-coffre", screen(vault)),
            shot("extension-prete", screen(ready)), shot("extension-cachee", screen(covered)), shot("extension-panne", screen(trouble)),
        ])
        try await shoot(stage, [
            shot("extension-verrouillee", screen(locked), isLarge: true),
            shot("extension-creer-passkey", screen(passkey), isLarge: true),
            shot("extension-liste", screen(list), size: Self.tall, isLarge: true),
            shot("extension-codes", screen(codes), isLarge: true),
            shot("extension-mettre-a-jour", screen(changed), size: Self.tall, isLarge: true),
            shot("extension-forger", screen(forge), size: Self.tall, isLarge: true),
            shot("extension-prete", screen(ready), isLarge: true), shot("extension-cachee", screen(covered), isLarge: true),
            shot("extension-panne", screen(trouble), isLarge: true),
        ])
    }

    /// Les rappels : coupés, activés, puis refusés par iOS.
    func testReminders() async throws {
        let stage = Stage(try FakeDevice(self), reminders: FakeReminders())
        try await stage.vault.startNew()
        let settings = SettingsView { _ in }
        try await shoot(stage, [shot("reglages-rappels-coupes", settings, size: Self.tall, styles: [.dark])])
        _ = await stage.vault.setReminders(true)
        try await shoot(stage, [
            shot("reglages-rappels", settings, size: Self.tall, styles: [.dark]),
            shot("reglages-rappels", settings, size: Self.tall, isLarge: true),
        ])
        let refused = Stage(try FakeDevice(self), reminders: FakeReminders(.refused))
        try await refused.vault.startNew()
        refused.settings.reminders = true
        try await shoot(refused, [shot("reglages-rappels-refuses", settings, size: Self.tall)])
    }

    /// Accueil, sécurité, confidentialité, protections et réglages.
    func testControlAndSettings() async throws {
        let (stage, _) = try await filledStage()
        try await stage.vault.setSync(true)
        func page(_ name: String, _ route: ControlRoute, size: CGSize = ScreenshotTests.phone, isLarge: Bool = false) -> Shot {
            shot(name, NavigationStack { ControlScreen(route: route) { _ in } }, size: size, isLarge: isLarge)
        }
        try await shoot(stage, [
            shot("accueil", HomeView { _ in }, size: Self.tall),
            shot("reglages", SettingsView { _ in }, size: Self.tall),
            page("securite", .security, size: Self.tall), page("fuites", .leaks), page("journal", .journal),
            page("confidentialite", .privacy, size: Self.tall), page("protections", .crypto, size: Self.tall),
            page("icloud", .sync), page("remplissage", .autofill), page("licences", .licences),
            shot("accueil", HomeView { _ in }, size: Self.tall, isLarge: true),
            page("securite", .security, size: Self.tall, isLarge: true),
        ])
        stage.vault.lock()
        await stage.vault.refresh()
        try await shoot(stage, [shot("accueil-verrouille", HomeView { _ in })])
        let empty = try await openStage()
        try await shoot(empty, [shot("accueil-vide", HomeView { _ in }), shot("coffre-vide", VaultView())])
    }

    // MARK: Coffre fermé

    /// Chaque état du démarrage, avec les choix que ses règles donnent.
    func testEveryClosedState() async throws {
        let stage = Stage(try FakeDevice(self))
        let old: OldParts = [.vault, .identity]
        let states: [(String, StartupState, StartupFacts)] = [
            ("premiere-ouverture", .fresh(.none), facts(.new)),
            ("premiere-ouverture-icloud", .fresh(.ready), facts(.new, cloud: .ready)),
            ("premiere-ouverture-attente", .fresh(.keyPending), facts(.new, cloud: .keyPending)),
            ("mise-a-jour", .upgrade(old), facts(.new, old: old)),
            ("verrouille", .closed(nil), facts(.present)),
            ("verrouille-renouvellement", .closed(.renewal), facts(.present)),
            ("retour-interrompu", .closed(.returning), facts(.present)),
            ("panne-disparu", .blocked(.databaseMissing), facts(.missing, old: .vault, cloud: .ready)),
            ("panne-coffre-de-cote", .blocked(.databaseDamaged), facts(.present, hasAside: true)),
            ("panne-abime", .blocked(.databaseDamaged), facts(.present)),
            ("panne-ancien", .blocked(.databaseOlder), facts(.present, cloud: .ready)),
            ("panne-version", .blocked(.databaseNewer), facts(.present)),
            ("panne-cles-perdues", .blocked(.keysLost), facts(.present)),
            ("panne-cles-etrangeres", .blocked(.wrongKeys), facts(.present)),
            ("panne-enclave", .blocked(.keysRefused), facts(.present)),
            ("panne-reprise", .blocked(.oldDataUnreadable(old)), facts(.new, old: old)),
            ("panne-passagere", .blocked(.unavailable), facts(.present)),
        ]
        var shots = [shot("presentation", OnboardingView {}), shot("masque", PrivacyOverlay())]
        for (name, state, facts) in states {
            let status = VaultStatus(
                state: state, choices: Startup.choices(state, facts), protection: .secureEnclave,
                needsAuthentication: true, sync: SyncStatus(), hasAside: false,
                message: state == .blocked(.unavailable) ? "Le trousseau n'a pas répondu." : nil
            )
            let screen = VaultStatusView(status: status) { _ in }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(ForgeBackground(intensity: 0.6))
            // Les pannes ont toutes le même dessin : une seule apparence suffit.
            shots.append(shot(name, screen, styles: name.hasPrefix("panne") ? [.light] : [.light, .dark]))
            if state == .blocked(.databaseMissing) { shots.append(shot(name, screen, isLarge: true)) }
        }
        let working = WorkingView(title: "Mise à jour du coffre", message: "Chaque entrée est reprise, puis relue.")
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .background(ForgeBackground(intensity: 0.6))
        shots.append(shot("mise-a-jour-en-cours", working))
        try await shoot(stage, shots)
    }

    /// La mise à jour depuis un vrai coffre de KeyForge 1, de l'écran d'accueil au compte rendu.
    func testUpgrade() async throws {
        let device = try FakeDevice(self)
        try device.installKeyForge1("vault-v2.sealed.txt")
        try device.installIdentity()
        let stage = Stage(device)
        await stage.vault.refresh()
        try await shoot(stage, [shot("mise-a-jour-coffre", VaultView(), styles: [.light])])
        let isOpen = await stage.vault.unlock()
        XCTAssertTrue(isOpen)
        let report = try XCTUnwrap(stage.vault.upgradeReport)
        try await shoot(stage, [shot("mise-a-jour-compte-rendu", UpgradeReportView(report: report) {})])
    }

    // MARK: Dessin

    private func facts(
        _ folder: VaultFolder.Status, old: OldParts = [], cloud: CloudCopy = .none, hasAside: Bool = false
    ) -> StartupFacts {
        StartupFacts(folder: folder, keys: .ready, old: old, cloud: cloud, hasAside: hasAside)
    }

    /// Dessine les écrans dans chaque apparence et les joint aux résultats. Par lots, pour ne pas attendre
    /// chacun d'eux.
    private func shoot(_ stage: Stage, _ shots: [Shot]) async throws {
        let scene = try XCTUnwrap(UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.first)
        for start in stride(from: 0, to: shots.count, by: 4) {
            let batch = shots[start..<min(start + 4, shots.count)].flatMap { shot in shot.styles.map { (shot, $0) } }
            let windows = batch.map { shot, style in window(shot, style, stage, scene) }
            defer { windows.forEach { $0.isHidden = true } }
            // Le temps de lire le coffre, et que les apparitions en cascade se terminent. Attendre ainsi, et
            // non en faisant tourner la boucle, laisse le fil principal aux tâches des vues.
            try await Task.sleep(for: .seconds(4))
            // Le cœur répond dans l'ordre : ces lectures finies, celles des écrans le sont aussi. Deux fois,
            // pour celles qui en appellent une autre.
            for _ in 0..<2 {
                if stage.vault.isOpen { _ = try? await stage.vault.read { try $0.vaults() } }
                try await Task.sleep(for: .seconds(1))
            }
            // Personne ne touche l'écran : sur un banc d'essai lent, le coffre se verrouillerait en route.
            stage.vault.noteActivity()
            let format = UIGraphicsImageRendererFormat()
            format.scale = 2
            for ((shot, style), window) in zip(batch, windows) {
                let image = UIGraphicsImageRenderer(size: shot.size, format: format).image { _ in
                    _ = window.drawHierarchy(in: window.bounds, afterScreenUpdates: true)
                }
                XCTAssertTrue(hasContent(image), "\(shot.name) est vide")
                let attachment = XCTAttachment(image: image)
                attachment.name = "\(shot.name)-\(style == .light ? "clair" : "sombre")"
                attachment.lifetime = .keepAlways
                add(attachment)
            }
        }
    }

    private func window(_ shot: Shot, _ style: UIUserInterfaceStyle, _ stage: Stage, _ scene: UIWindowScene) -> UIWindow {
        let window = UIWindow(windowScene: scene)
        window.frame = CGRect(origin: .zero, size: shot.size)
        window.overrideUserInterfaceStyle = style
        let host = UIHostingController(
            rootView: shot.screen
                .environment(shot.navigation)
                .environment(stage.settings)
                .environment(stage.vault)
                .environment(stage.generator)
                .environment(ToastCenter())
                .tint(.ember)
                .transaction { $0.animation = nil }
        )
        // Le simulateur est un iPhone : un écran d'iPad se croit large.
        if shot.size.width >= 700 {
            host.traitOverrides.horizontalSizeClass = .regular
        } else if style == .dark {
            host.traitOverrides.preferredContentSizeCategory = .extraExtraExtraLarge
        }
        window.rootViewController = host
        window.isHidden = false
        window.layoutIfNeeded()
        // Les marges viennent de l'appareil simulé, qui n'a pas la taille dessinée ici.
        let real = window.safeAreaInsets
        host.additionalSafeAreaInsets = UIEdgeInsets(
            top: 59 - real.top, left: -real.left, bottom: 34 - real.bottom, right: -real.right
        )
        return window
    }

    /// Vrai si l'image n'est pas d'une seule couleur.
    private func hasContent(_ image: UIImage) -> Bool {
        let side = 24
        var pixels = [UInt8](repeating: 0, count: side * side * 4)
        guard let source = image.cgImage,
              let context = CGContext(
                data: &pixels, width: side, height: side, bitsPerComponent: 8, bytesPerRow: side * 4,
                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
              )
        else { return false }
        context.draw(source, in: CGRect(x: 0, y: 0, width: side, height: side))
        let greens = stride(from: 1, to: pixels.count, by: 4).map { pixels[$0] }
        return Int(greens.max() ?? 0) - Int(greens.min() ?? 0) > 12
    }
}
