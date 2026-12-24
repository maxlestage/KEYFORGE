// L'essai du pont : l'API Swift que l'app utilise, contre le vrai cœur Rust.
// Lancé par scripts/tester-pont-swift.sh, sous Linux comme sous macOS.

import Foundation

@main
struct Main {
    static func main() async {
        await run("coffre : créer, enregistrer, verrouiller, rouvrir", vaultLifecycle)
        await run("coffre : erreurs typées", typedErrors)
        await run("entrées : tous les types font l'aller et retour", everyPayload)
        await run("entrées : chaque champ passe le pont intact", everyField)
        await run("entrées : clé SSH et certificat collés", pastedKeys)
        await run("entrées : listes, historique, corbeille", itemActions)
        await run("types : dates, chemins, secrets masqués", boundaryTypes)
        await run("codes : TOTP, HOTP, codes de secours", validationCodes)
        await run("générateur et analyse", generator)
        await run("remplissage : instantané, dépôt, passkey", autofill)
        await run("remplissage : reprendre un instantané", autofillImport)
        await run("sauvegarde et restauration", backupAndRestore)
        await run("documents, import, export", documentsAndTransfer)
        await run("reprise de KeyForge 1", migration)
        await run("partage entre deux sessions", sharing)
        await run("identités et signature", identities)
        await run("projets et .env", projects)
        await run("tableau de bord, journal, confidentialité", dashboardAndPrivacy)
        await run("synchronisation de deux appareils", synchronisation)
        await run("accès concurrents", concurrency)
        finish()
    }
}
