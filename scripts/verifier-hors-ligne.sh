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

# 3. Le code Swift n'utilise aucune API réseau, y compris celles qui en ouvrent une sans le dire :
#    AsyncImage, AVPlayer et AVURLAsset lisent une adresse, `contentsOf:` aussi.
types='(NS)?URLSession\w*|NSURLConnection|URLRequest|CFSocket\w*|CFStream\w*|CFHTTP\w*|CFReadStreamCreateForHTTP\w*'
types+='|NWConnection\w*|NWListener|NWBrowser|NWPathMonitor|NetService\w*|MCSession|MultipeerConnectivity'
types+='|WK\w*WebView\w*|SFSafariViewController|ASWebAuthenticationSession|CloudKit|CKContainer|NSUbiquitousKeyValueStore'
types+='|MXMetricManager|AsyncImage|AVPlayer\w*|AVQueuePlayer|AVURLAsset|SCNetworkReachability\w*'
appels='(socket|getaddrinfo|gethostbyname2?|res_n?query)[[:space:]]*\(|contentsOf:[[:space:]]*URL\(string:'
modules='Network|NetworkExtension|CFNetwork|FoundationNetworking|WebKit|SafariServices|CloudKit|MultipeerConnectivity|MetricKit|Firebase\w*|Sentry\w*'
import='^[[:space:]]*(@\w+(\([^)]*\))?[[:space:]]+)*((public|package|internal|private|fileprivate)[[:space:]]+)?import[[:space:]]+((class|struct|enum|protocol|func|var|let|typealias)[[:space:]]+)?'
if grep -rnE "\b($types)\b|\b($appels)|$import($modules)\b" ios/KeyForge ios/KeyForgeAutoFill --include='*.swift'; then
  echo "::error::L'app utilise une API réseau."; status=1
fi

# 4. La synchronisation par le trousseau iCloud (en option, voulue par le propriétaire) reste
#    dans le fichier qui en a la charge : aucun autre ne crée d'élément synchronisable.
if grep -rln 'kSecAttrSynchronizable' ios/KeyForge ios/KeyForgeAutoFill --include='*.swift' \
    | grep -vE '/CloudSync\.swift$'; then
  echo "::error::Un élément synchronisable du trousseau est utilisé hors de CloudSync."; status=1
fi

# 5. Rien ne s'ajoute au projet Xcode : ni paquet Swift, ni bibliothèque. Seul le cœur est lié.
projet=ios/KeyForge.xcodeproj/project.pbxproj
if grep -nE 'XC(Remote|Local)SwiftPackageReference|XCSwiftPackageProductDependency' "$projet" \
  || [ -n "$(find ios -name Package.resolved)" ]; then
  echo "::error::Le projet Xcode a un paquet Swift."; status=1
fi
if grep -nE 'path = [^;]+\.(xcframework|framework|dylib|tbd|a)"?;' "$projet" | grep -vF 'path = Frameworks/KeyForgeCore.xcframework;'; then
  echo "::error::Le projet Xcode lie une bibliothèque qui n'est pas le cœur."; status=1
fi

[ "$status" -eq 0 ] && echo "Politique hors ligne respectée."
exit $status
