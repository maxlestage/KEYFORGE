# Banc de la session, sans Mac

`scripts/tester-session-swift.sh` compile sous Linux ce que l'app met entre ses vues et le cœur
(`ios/KeyForge/Session`, `AppSettings`, trousseau et dossier), le lie au vrai cœur Rust, et lance les
mêmes tests XCTest que Xcode (`ios/KeyForgeTests`).

Ce dossier remplace ce qui n'existe que chez Apple :

- `Security` : un trousseau en mémoire, avec ses groupes et ses éléments synchronisables ;
- `LocalAuthentication` : un contexte que rien n'authentifie ;
- `VaultEnclave` : l'enveloppe des clés, **sans aucune cryptographie**. La vraie est couverte par
  `VaultEnclaveTests`, sur simulateur.

Rien d'ici n'entre dans l'app.
