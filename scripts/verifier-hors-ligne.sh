#!/usr/bin/env bash
# Politique réseau de KeyForge : ni le cœur Rust, ni l'app, ni l'extension ne contiennent de
# client réseau, de SDK d'analyse ou de rapport de plantage. Échoue si l'un apparaît.
set -euo pipefail
cd "$(dirname "$0")/.."
status=0

# 1. L'arbre de dépendances réellement compilé dans l'app (sans les outils ni les tests).
interdites='^(reqwest|hyper|hyper-util|ureq|curl|curl-sys|isahc|attohttpc|surf|h2|h3|quinn|tungstenite|tokio-tungstenite|tokio|async-std|smol|mio|socket2|native-tls|openssl|openssl-sys|rustls|trust-dns-resolver|hickory-resolver|sentry|opentelemetry|tonic|libp2p|ssh2|russh|lettre)$'
for crate in $(ls crates | grep -v testkit); do
  # Un `cargo tree` en échec arrête tout : un arbre qu'on n'a pas lu ne prouve rien.
  arbre=$(cargo tree --quiet --locked -p "$crate" -e normal --target aarch64-apple-ios --prefix none --format '{lib}')
  trouvees=$(tr '_' '-' <<<"$arbre" | sort -u | grep -E "$interdites" || true)
  if [ -n "$trouvees" ]; then
    echo "::error::$crate dépend d'une bibliothèque réseau : $(echo $trouvees)"; status=1
  fi
done

# 2. Le code Rust du cœur n'ouvre pas de connexion et ne résout aucun nom. Les types d'adresse
#    (IpAddr…), qui ne font que lire un texte, sont les seuls permis dans `net`.
if grep -rnE 'Tcp(Stream|Listener)|UdpSocket|Unix(Stream|Listener|Datagram)|ToSocketAddrs|to_socket_addrs|lookup_host' crates/*/src \
  || grep -rnE '\b(std|core)::net\b' crates/*/src \
    | grep -vE '\b(std|core)::net::(\{(Ip(v4|v6)?Addr(, )?)+\}|Ip(v4|v6)?Addr\b)'; then
  echo "::error::Le cœur Rust utilise le réseau."; status=1
fi

# 3. Le code Swift n'utilise aucune API réseau.
if grep -rnE '\b(URLSession|NSURLConnection|URLRequest|CFSocket|CFStream|NWConnection|NWListener|NWBrowser|MultipeerConnectivity|WKWebView|SFSafariViewController|CloudKit|CKContainer|NSUbiquitousKeyValueStore|MXMetricManager)\b|^\s*import (Network|WebKit|CloudKit|MultipeerConnectivity|MetricKit|Firebase.*|Sentry)\b' \
    ios/KeyForge ios/KeyForgeAutoFill --include='*.swift'; then
  echo "::error::L'app utilise une API réseau."; status=1
fi

# 4. La synchronisation par le trousseau iCloud (en option, voulue par le propriétaire) reste
#    dans les fichiers qui en ont la charge : aucun autre ne crée d'élément synchronisable.
if grep -rln 'kSecAttrSynchronizable' ios/KeyForge ios/KeyForgeAutoFill --include='*.swift' \
    | grep -vE '/(KeychainStore|LegacyMigration|CloudSync)\.swift$'; then
  echo "::error::Un élément synchronisable du trousseau est utilisé hors de CloudSync."; status=1
fi

[ "$status" -eq 0 ] && echo "Politique hors ligne respectée."
exit $status
