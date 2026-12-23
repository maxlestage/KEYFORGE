import XCTest
@testable import KeyForge

/// Un coffre rempli de données inventées : chaque type d'entrée, un projet, des identités, un correspondant et
/// une sauvegarde. Les captures d'écran s'en servent.
struct SampleVault {
    static let link: SecretString = "otpauth://totp/Banque:ada?secret=JBSWY3DPEHPK3PXP&issuer=Banque"

    /// Les entrées, par titre.
    private(set) var items: [String: UUID] = [:]
    private(set) var project = UUID()
    /// Un secret du projet, à renouveler.
    private(set) var secret = UUID()
    private(set) var identity = UUID()
    /// Un contact dont l'empreinte n'a pas été comparée, et qui a écrit un message.
    private(set) var contact = UUID()

    func item(_ title: String) throws -> UUID { try XCTUnwrap(items[title]) }

    @MainActor
    static func fill(_ vault: VaultStore, for test: XCTestCase) async throws -> SampleVault {
        var sample = SampleVault()
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        test.addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        try await vault.createVault(VaultDetails(name: "Travail", icon: "briefcase.fill", color: "violet"))
        let bank = Login(
            username: "ada@example.com", password: "Tr0uv3-moi!Si_tu(Peux)", urls: ["https://banque.example"], otp: link
        )
        let entries: [(String, Payload, Bool)] = [
            ("Banque", .login(bank), true),
            ("Courriel", .login(Login(username: "ada", password: "N0uveau-Courriel!2026", urls: ["mail.example"])), true),
            ("Forum", .login(Login(username: "ada", password: "azerty", urls: ["forum.example"])), false),
            ("Carte bleue", .payment(Payment(
                holder: "Ada Lovelace", number: "4242 4242 4242 4242", expiryMonth: 9, expiryYear: 2030, securityCode: "123"
            )), false),
            ("Porte du garage", .secureNote(SecureNote(content: "Le code change le premier du mois.")), false),
            ("Serveur", .sshKey(SshKey(
                algorithm: "ssh-ed25519", publicKey: "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexemple ada@mac",
                privateKey: "-----BEGIN OPENSSH PRIVATE KEY-----", fingerprint: "SHA256:exempleexempleexempleexempleexemple"
            )), false),
            ("Ancien compte", .login(Login(username: "ada", password: "Vi3ux-compte!", urls: ["ancien.example"])), false),
        ]
        for (title, payload, isFavorite) in entries {
            sample.items[title] = try await vault.add(
                title: title, payload: payload, notes: title == "Banque" ? "Code client 0042" : "", isFavorite: isFavorite
            )
        }
        try await vault.trash([sample.item("Ancien compte")])

        // Une version passée, un dossier et une étiquette.
        let id = try sample.item("Banque")
        let original = ItemDraft(try await vault.item(id))
        var draft = original
        (draft.folder, draft.tags, draft.notes) = ("Maison/Argent", ["famille"], "Code client 0043")
        try await vault.update(id, with: draft, since: original)

        var codes = RecoveryDraft()
        (codes.service, codes.list) = ("GitHub", "k7f2-91xa\n3mzp-77qd\nh2s8-40bn")
        var recovery = try XCTUnwrap(ItemDraft(new: .recovery))
        recovery.content = .recovery(codes)
        let created = try await vault.create(recovery)
        let codesID = try XCTUnwrap(created.first)
        sample.items["GitHub"] = codesID
        _ = try await vault.takeRecoveryCode(of: codesID)

        let file = folder.appendingPathComponent("Bail.txt")
        try Data("Contrat de location".utf8).write(to: file)
        let dotenv = try Dotenv.parse(text: "API_KEY=abcdef\nDATABASE_URL=postgres://localhost\nSESSION_SECRET=x1y2z3\n")
        let (document, project, secret) = try await vault.change { session in
            let home = try session.vaults()[0].id
            let document = try session.addDocument(
                file: file, document: NewDocument(vault: home, mime: "text/plain", title: "Bail")
            )
            let project = try session.createProject(name: "Boutique", description: "Le site de vente")
            for environment in ["test", "production"] {
                _ = try session.importDotenv(project: project, environment: environment, vault: home, file: dotenv)
            }
            let secrets = try session.environmentSecrets(project: project, environment: "production")
            let secret = secrets[0].item.id
            _ = try session.setRotation(id: secret, everyDays: 10)
            return (document, project, secret)
        }
        (sample.items["Bail"], sample.project, sample.secret) = (document, project, secret)

        // Un vrai correspondant : un contact à vérifier, un message à ranger.
        let friend = try FakeDevice(test).store().0
        try await friend.startNew()
        let bundle = try await friend.change(.none) { try $0.identityPublicKey(id: $0.ensureIdentity().id) }
        let (identity, contact, own) = try await vault.change(.none) { session in
            _ = try session.createIdentity(name: "Contrats", kind: .signing)
            return (
                try session.createIdentity(name: "MacBook", kind: .ssh(.ed25519)),
                try session.addContact(name: "Grace", bundle: bundle),
                try session.identityPublicKey(id: session.ensureIdentity().id)
            )
        }
        (sample.identity, sample.contact) = (identity, contact)
        let sealed = try await friend.change(.none) {
            try $0.seal(.text("Le code du portail : 4207"), for: .bundle(own, name: "Ada"), delivery: .conversation, directory: folder)
        }
        _ = try await vault.change { try $0.openMessages(sealed.token) }

        let backup = folder.appendingPathComponent("exemple.keyforge")
        try await vault.change(.none) {
            _ = try $0.createBackup(
                file: backup, phrase: "une longue phrase pour la capture",
                request: BackupRequest(scope: .complete, cost: .minimum)
            )
        }
        return sample
    }
}

extension VaultStore {
    /// Un coffre neuf, ouvert.
    func startNew() async throws {
        await refresh()
        let isOpen = await proceed(with: .start)
        XCTAssertTrue(isOpen)
    }
}
