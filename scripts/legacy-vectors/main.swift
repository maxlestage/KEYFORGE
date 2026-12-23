import Foundation

// Produit les vecteurs de `vectors/legacy` avec le code Swift de KeyForge 1, ou relit un
// dossier écrit par le cœur Rust :
//
//     legacy-vectors generate <dossier>
//     legacy-vectors verify <dossier>

let crypto = AppleCrypto.self
let phrase = "phrase FACTICE des vecteurs KeyForge 🥦"
let arguments = CommandLine.arguments
guard arguments.count == 3 else { fatalError("usage : legacy-vectors generate|verify <dossier>") }
let folder = URL(fileURLWithPath: arguments[2], isDirectory: true)

func write(_ name: String, _ data: Data) throws { try data.write(to: folder.appendingPathComponent(name)) }
func write(_ name: String, _ text: String) throws { try write(name, Data(text.utf8)) }
func read(_ name: String) throws -> String {
    String(decoding: try Data(contentsOf: folder.appendingPathComponent(name)), as: UTF8.self)
}
func hex(_ bytes: [UInt8]) -> String { bytes.map { String(format: "%02x", $0) }.joined() }
func unhex(_ text: String) -> [UInt8] {
    let digits = Array(text.trimmingCharacters(in: .whitespacesAndNewlines).utf8)
    return stride(from: 0, to: digits.count, by: 2).map {
        UInt8(String(decoding: digits[$0..<($0 + 2)], as: UTF8.self), radix: 16)!
    }
}

// MARK: Ce que Rust doit retrouver

/// Une entrée telle que Swift la lit, dates en millisecondes Unix.
struct Expected: Codable, Equatable {
    var id, title, username, website, password, notes: String
    var totp: String?
    var favorite: Bool
    var createdAt, updatedAt: Int64
    /// Le code de validation à l'instant `codeTime`, quand KeyForge 1 sait en calculer un.
    var code: String?
}

let codeTime: TimeInterval = 1_798_761_600 // 1er janvier 2027 à minuit UTC

func millis(_ date: Date) -> Int64 { Int64((date.timeIntervalSince1970 * 1000).rounded()) }

func expected(_ items: [VaultItem]) -> [Expected] {
    items.map {
        Expected(
            id: $0.id.uuidString, title: $0.title, username: $0.username, website: $0.website,
            password: $0.password, notes: $0.notes, totp: $0.totp, favorite: $0.isFavorite,
            createdAt: millis($0.createdAt), updatedAt: millis($0.updatedAt),
            code: $0.oneTimeCode?.code(at: Date(timeIntervalSince1970: codeTime))
        )
    }
}

func pretty<T: Encodable>(_ value: T) throws -> Data {
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.sortedKeys, .prettyPrinted, .withoutEscapingSlashes]
    return try encoder.encode(value) + Data("\n".utf8)
}

// MARK: Le contenu

func uuid(_ n: Int) -> UUID { UUID(uuidString: String(format: "4B460000-0000-4000-8000-%012X", n))! }
let t0 = Date(timeIntervalSinceReferenceDate: 800_000_000.123)

func item(
    _ n: Int, _ title: String, _ username: String = "", _ website: String = "", _ password: String = "",
    notes: String = "", totp: String? = nil, favorite: Bool = false, created: Double = 0, updated: Double = 0
) -> VaultItem {
    VaultItem(
        id: uuid(n), title: title, username: username, website: website, password: password, notes: notes,
        totp: totp, isFavorite: favorite, createdAt: t0.addingTimeInterval(created),
        updatedAt: t0.addingTimeInterval(created + updated)
    )
}

/// Tous les cas particuliers que l'app a pu enregistrer.
let varied: [VaultItem] = [
    item(1, "Banque Élégante", "élodie@exemple.fr", "https://www.banque.example/espace/login?x=1&y=2",
         "Mot2Passe\"FACTICE\\/é", notes: "Ligne 1\nLigne 2\r\n\tLigne 3 « à garder »", favorite: true, updated: 86_400.5),
    item(2, "🥦 Brocolis 👩‍👩‍👧", "agent🕵️", "brocolis.example", "🔐🔑 FACTICE ñ ß 漢字 العربية"),
    item(3, "Avec code", "moi", "https://code.example", "p-FACTICE-3",
         totp: "otpauth://totp/Banque:moi?secret=JBSWY3DPEHPK3PXP&issuer=Banque&algorithm=SHA1&digits=6&period=30"),
    item(4, "Code seul", "", "forum.example", "",
         totp: "otpauth://totp/ACME%20Co:john.doe@email.com?secret=HXDMVJECJJWSRB3HWIZR4IFUGFTMXBOZ&issuer=ACME%20Co&algorithm=SHA256&digits=8&period=60"),
    item(5, "Secret nu", "moi@exemple.fr", "nu.example", "p5", totp: "jbsw y3dp ehpk 3pxp"),
    item(6, "Code illisible", "moi", "abime.example", "p6", totp: "n'importe quoi, mais à garder"),
    item(7, "Code vide", "moi", "", "p7", totp: ""),
    item(8, "", "sans-titre", "https://www.titre-vide.example/a", "p8"),
    item(9, "Sans site ni identifiant", "", "", "=1+1;FACTICE,\"csv\""),
    item(10, "", "", "", ""),
    item(11, " Espaces ", " espaces ", " espaces.example ", " mot de passe avec espaces ", notes: "\n\n"),
    item(12, "Contrôles", "a\u{0}b\u{1F}", "", "tab\tnul\u{0}fin", notes: "\u{2028}\u{FEFF}fin"),
    // Avant 1970, avant 2001, et l'horloge d'un iPhone réglée très loin.
    VaultItem(id: uuid(13), title: "Dates", password: "p13", createdAt: Date(timeIntervalSince1970: 1.5),
              updatedAt: Date(timeIntervalSinceReferenceDate: -0.25)),
    VaultItem(id: uuid(14), title: "Dates absurdes", password: "p14", createdAt: .distantPast, updatedAt: .distantFuture),
]

func numbered(_ n: Int) -> VaultItem {
    var totp: String?
    if n % 7 == 0 { totp = "otpauth://totp/Site\(n):u\(n)?secret=JBSWY3DPEHPK3PXP&digits=\(6 + n % 3)" }
    let password = "FACTICE-\(n)-" + String(repeating: "x", count: n)
    return item(
        100 + n, "Entrée n° \(n)", "utilisateur\(n)@exemple.fr", "https://site\(n).example", password,
        notes: n % 5 == 0 ? "Note \(n)\nsuite" : "", totp: totp, favorite: n % 10 == 0,
        created: Double(n) * 3600.25, updated: Double(n) * 60.001
    )
}

let fifty: [VaultItem] = (0..<50).map(numbered)

/// Un coffre d'avant les codes de validation et les suppressions.
let old: [VaultItem] = Array(varied.prefix(2)) + [item(20, "Ancienne entrée", "vieux", "vieux.example", "FACTICE-vieux")]

/// Les coffres de deux appareils, à fusionner par `VaultMerge` : toutes les combinaisons d'une
/// entrée absente, ancienne ou récente de chaque côté, et d'une suppression absente, antérieure,
/// au même instant ou postérieure de chaque côté.
let (mergeLocal, mergeCloud): (VaultContents, VaultContents) = {
    var local = VaultContents(), cloud = VaultContents()
    let versions: [Double?] = [nil, 0, 100.25, 200.5]
    let deletions: [Double?] = [nil, 50, 100.25, 300]
    var n = 2000
    for localVersion in versions {
        for cloudVersion in versions {
            for localDeletion in deletions {
                for cloudDeletion in deletions {
                    n += 1
                    func version(_ where_: String, _ at: Double) -> VaultItem {
                        item(n, "Fusion \(n) \(where_)", "moi", "fusion\(n).example", "FACTICE-\(where_)-\(n)",
                             notes: "version \(at) \(where_)", created: Double(n % 5), updated: at - Double(n % 5))
                    }
                    if let at = localVersion { local.items.append(version("local", at)) }
                    if let at = cloudVersion { cloud.items.append(version("icloud", at)) }
                    if let at = localDeletion { local.deleted[uuid(n).uuidString] = t0.addingTimeInterval(at) }
                    if let at = cloudDeletion { cloud.deleted[uuid(n).uuidString] = t0.addingTimeInterval(at) }
                }
            }
        }
    }
    // Une suppression de plus d'un an compte encore, une dernière fois.
    cloud.items.append(item(3000, "Supprimée depuis longtemps", created: -9e7))
    local.deleted[uuid(3000).uuidString] = t0.addingTimeInterval(-8e7)
    return (local, cloud)
}()

// MARK: Écriture

func generate() throws {
    let key = Brocolis.randomBytes(32)
    var contents = VaultContents(items: varied)
    contents.deleted = [
        uuid(900).uuidString: t0.addingTimeInterval(10.75),
        uuid(901).uuidString: t0.addingTimeInterval(-3600),
    ]
    try write("vault-v2.sealed.txt", VaultSeal.seal(contents, key: key, crypto: crypto))
    try write("vault-v2.expected.json", pretty(expected(varied)))
    try write("vault-v2.deleted.json", pretty(contents.deleted.mapValues(millis)))

    try write("vault-50.sealed.txt", VaultSeal.seal(fifty, key: key, crypto: crypto))
    try write("vault-50.expected.json", pretty(expected(fifty)))

    // Les formats d'avant : la liste des entrées, en clair ou scellée.
    let array = try JSONEncoder().encode(old)
    try write("vault-array.plain.json", array)
    let sealedArray = try BrocolisV4.encryptPSK(String(decoding: array, as: UTF8.self), key: key, crypto: crypto)
    try write("vault-array.sealed.txt", sealedArray)
    try write("vault-array.expected.json", pretty(expected(old)))

    // Une sauvegarde garde ses dates à la seconde (ISO 8601).
    let params = BrocolisArgon2Params.minimum
    let backup = try VaultBackup.export(varied, phrase: phrase, params: params, crypto: crypto, date: t0)
    try write("backup-v4.txt", "Ma sauvegarde KeyForge (FACTICE) :\n" + backup + "Fin.\n")
    try write("backup-v4.expected.json", pretty(expected(try VaultBackup.open(backup, phrase: phrase, crypto: crypto))))

    // La première version des sauvegardes : clé v1 (PBKDF2, reprise d'un vecteur fait par
    // brocolis-proto, l'app ne sait que la lire) et jeton v1 ; et la liste nue des entrées.
    let v1Key = unhex(try read("v1-key.hex"))
    let protectedV1 = try read("v1-protected-key.txt")
    let encoder = JSONEncoder()
    encoder.dateEncodingStrategy = .iso8601
    encoder.outputFormatting = [.sortedKeys]
    let payload = try encoder.encode(VaultBackupPayload(exportedAt: t0, items: old))
    let tokenV1 = try Brocolis.sealTokenV1(
        String(decoding: payload, as: UTF8.self), key: v1Key, nonce: Brocolis.randomBytes(12), crypto: crypto)
    let backupV1 = protectedV1 + "\n" + tokenV1 + "\n"
    try write("backup-v1.txt", backupV1)
    try write("backup-v1.expected.json", pretty(expected(try VaultBackup.open(backupV1, phrase: phrase, crypto: crypto))))

    let bareKey = Brocolis.randomBytes(32)
    let protected = try Brocolis.protectKeyV2(
        bareKey, phrase: phrase, params: params, salt: Brocolis.randomBytes(16), nonce: Brocolis.randomBytes(12), crypto: crypto)
    let bare = try BrocolisV4.encryptPSK(
        String(decoding: try encoder.encode(old), as: UTF8.self), key: bareKey, crypto: crypto)
    let bareBackup = protected + "\n" + bare
    try write("backup-array.txt", bareBackup)
    try write("backup-array.expected.json", pretty(expected(try VaultBackup.open(bareBackup, phrase: phrase, crypto: crypto))))

    // Une identité post-quantique et un message chiffré pour elle.
    var device = BrocolisDevice.generate(now: t0)
    device.publishedBundle = try device.bundle(crypto: crypto).bytes
    let sender = BrocolisDevice.generate(now: t0)
    let bundle = try device.bundle(crypto: crypto)
    let first = try BrocolisV4.encrypt("Déjà lu (FACTICE)", to: bundle, from: sender, crypto: crypto)
    _ = try BrocolisV4.accept(first, device: &device, crypto: crypto, now: t0.addingTimeInterval(60))
    let text = "Secret partagé FACTICE 🥦\nSur deux lignes, avec des accents : éàü."
    let message = try BrocolisV4.encrypt(text, to: bundle, from: sender, crypto: crypto)
    let encoderDevice = JSONEncoder()
    encoderDevice.outputFormatting = [.sortedKeys]
    try write("device.json", encoderDevice.encode(device))
    try write("device-message.txt", message)
    try write("device-message-already-read.txt", first)
    try write("device.expected.json", pretty([
        "text": text,
        "senderFingerprint": try sender.exchangeFingerprint(crypto: crypto),
        "exchangeFingerprint": try device.exchangeFingerprint(crypto: crypto),
        "bundleFingerprint": bundle.fingerprint,
        "bundle": bundle.base64,
    ]))

    // En dernier : ce qui précède garde les mêmes octets.
    let cloudKey = Brocolis.randomBytes(32)
    try write("merge-local.sealed.txt", VaultSeal.seal(mergeLocal, key: key, crypto: crypto))
    try write("merge-cloud.sealed.txt", VaultSeal.seal(mergeCloud, key: cloudKey, crypto: crypto))
    let merged = VaultMerge.merge(mergeLocal, mergeCloud, now: t0.addingTimeInterval(86_400))
    try write("merge.expected.json", pretty(expected(merged.items)))

    try write("secrets.json", pretty([
        "cloudKeyHex": hex(cloudKey),
        "warning": "FACTICE : clés et phrase publiques, faites pour les tests. Ne jamais s'en servir.",
        "vaultKeyHex": hex(key),
        "phrase": phrase,
    ]))
}

// MARK: Relecture de ce que Rust a écrit

func verify() throws {
    let text = try read("rust-backup.txt")
    guard VaultBackup.looksLikeBackup(text) else { fatalError("sauvegarde non reconnue") }
    let items = expected(try VaultBackup.open(text, phrase: phrase, crypto: crypto))
    let wanted = try JSONDecoder().decode([Expected].self, from: Data(try read("rust-backup.expected.json").utf8))
    guard items.map({ var i = $0; i.code = nil; return i }) == wanted else {
        let found = String(decoding: try pretty(items), as: UTF8.self)
        fatalError("le contenu relu par Swift diffère : \(found)")
    }
    print("Swift relit la sauvegarde écrite par Rust : \(items.count) entrées identiques.")
}

switch arguments[1] {
case "generate": try generate()
case "verify": try verify()
default: fatalError("commande inconnue")
}
