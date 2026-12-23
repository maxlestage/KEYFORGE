//! Chaque page répond, dans chaque langue, avec ses balises ; la PWA, le plan du site et
//! la page « introuvable » sont en place. Sans réseau : le client de test de Paquets.

use keyforge_site::routes::{PageKind, Route};
use keyforge_site::server::app;

#[tokio::test]
async fn every_page_answers_in_both_languages() {
    let client = app().test().await;
    for route in Route::all() {
        let res = client.get(&route.path()).await;
        assert_eq!(res.status(), 200, "{}", route.path());
        let html = res.text();
        assert!(
            html.contains(&format!(r#"<html lang="{}""#, route.lang.code())),
            "{}",
            route.path()
        );
        assert!(html.contains("rel=\"canonical\""), "{}", route.path());
        assert!(html.contains("class=\"footer\""), "{}", route.path());
        // Chaque page charge le bundle (au moins un îlot : le thème, la PWA).
        assert!(html.contains("<active-island"), "{}", route.path());
    }
}

/// Un identifiant en double casse les références (`url(#…)`, ancres, `aria-*`) : le
/// dégradé du logo, par exemple, dépendrait du logo de l'introduction, masqué quand
/// les animations sont réduites.
#[tokio::test]
async fn ids_are_unique_on_every_page() {
    let client = app().test().await;
    for route in Route::all() {
        let html = client.get(&route.path()).await.text();
        let mut seen = std::collections::HashSet::new();
        for part in html.split(" id=\"").skip(1) {
            let id = part.split('"').next().unwrap_or_default();
            assert!(seen.insert(id), "{} : id « {id} » en double", route.path());
        }
    }
}

/// Les liens de la navigation ont un vrai texte pour les lecteurs d'écran, et aucun
/// `aria-label` n'est posé sur un élément qui n'y a pas droit (ARIA 1.2).
#[tokio::test]
async fn navigation_names_are_real_text() {
    let client = app().test().await;
    let html = client.get("/fr/").await.text();
    assert!(html.contains(r#"<span class="sr-only">Sécurité</span>"#));
    assert!(!html.contains(r#"class="roll" aria-label"#));
    assert!(!html.contains(r#"class="menu" aria-label"#));
    assert!(html.contains(r#"aria-controls="menu""#));
}

/// Le texte seulement : hors balises, scripts et styles.
fn visible_text(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let tag = &rest[start..];
        let skip = ["<script", "<style"]
            .iter()
            .find(|t| tag.starts_with(**t))
            .map(|t| format!("</{}>", &t[1..]));
        // Les titres sont découpés en `<span>` ; toute autre balise sépare deux textes.
        if !tag.starts_with("<span") && !tag.starts_with("</span") {
            text.push('\n');
        }
        rest = match skip.and_then(|end| tag.find(&end).map(|i| &tag[i..])) {
            Some(after) => &after[after.find('>').map_or(0, |i| i + 1)..],
            None => &tag[tag.find('>').map_or(tag.len(), |i| i + 1)..],
        };
    }
    text.push_str(rest);
    text
}

/// Minuscules, espaces et apostrophes ordinaires : pour comparer des phrases.
fn plain(text: &str) -> String {
    text.replace(['\u{a0}', '\u{202f}'], " ")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace('’', "'")
        .to_lowercase()
}

/// La première phrase qui affirme, sans condition, que le coffre n'est jamais synchronisé
/// ou ne quitte jamais l'appareil : la synchronisation iCloud est une option de l'app.
fn denies_sync(text: &str) -> Option<String> {
    const ABSOLUTE: [&str; 17] = [
        "jamais synchronis",
        "ni synchronis",
        "pas synchronis",
        "pas non plus synchronis",
        "quitte jamais votre iphone",
        "quittent jamais votre iphone",
        "uniquement sur votre iphone",
        "que sur votre appareil",
        "secrets ne peuvent pas partir",
        "never synced",
        "neither synced",
        "not synced",
        "never leave your iphone",
        "never leaves your iphone",
        "only on your iphone",
        "only on your device",
        "secrets cannot leave",
    ];
    const CONDITION: [&str; 6] = [
        "par défaut",
        "sans la synchronisation",
        "si vous",
        "by default",
        "without icloud sync",
        "if you",
    ];
    plain(text)
        .split(['.', '?', '!', '\n'])
        .find(|s| {
            ABSOLUTE.iter().any(|a| s.contains(a)) && !CONDITION.iter().any(|c| s.contains(c))
        })
        .map(|s| s.trim().to_owned())
}

/// En français, une espace insécable précède « ? ! : ; » et borde les guillemets : sans
/// elle, la ponctuation peut passer seule au début d'une ligne sur téléphone.
#[tokio::test]
async fn french_punctuation_never_starts_a_line() {
    let client = app().test().await;
    for route in Route::all().filter(|r| r.lang.code() == "fr") {
        let html = client.get(&route.path()).await.text();
        let text = visible_text(&html);
        for bad in [" ?", " !", " :", " ;", " »", "« "] {
            if let Some(i) = text.find(bad) {
                let from = text.floor_char_boundary(i.saturating_sub(40));
                panic!("{} : « {} »", route.path(), &text[from..i + bad.len()]);
            }
        }
    }
}

/// Le coffre peut être synchronisé par le trousseau iCloud (en option, coupée par
/// défaut) : aucune page, dans aucune langue, texte ou métadonnées, ne dit le contraire.
#[tokio::test]
async fn no_page_denies_the_icloud_option() {
    // Les anciennes formules sont bien reconnues ; les phrases conditionnelles passent.
    for old in [
        "Lié à cet appareil\u{a0}: ni synchronisé par iCloud, ni restauré sur un autre iPhone.",
        "Il n&#39;est pas non plus synchronisé par iCloud.",
        "Vos secrets ne quittent jamais votre iPhone.",
        "Since it is not synced, keep a copy of your most important logins.",
        "Your secrets are stored only on your device.",
    ] {
        assert!(denies_sync(old).is_some(), "{old}");
    }
    assert_eq!(
        denies_sync("Par défaut, vos secrets sont enregistrés uniquement sur votre iPhone."),
        None
    );

    let client = app().test().await;
    for route in Route::all() {
        let html = client.get(&route.path()).await.text();
        if let Some(s) = denies_sync(&visible_text(&html)) {
            panic!("{} : « {s} »", route.path());
        }
        // Descriptions, Open Graph et JSON-LD : tout ce qui est entre guillemets.
        if let Some(s) = html.split('"').find_map(denies_sync) {
            panic!("{} (métadonnées) : « {s} »", route.path());
        }
    }
}

/// La politique de confidentialité dit ce qui part dans iCloud, chez qui, et comment
/// l'arrêter.
#[tokio::test]
async fn the_privacy_page_explains_the_icloud_option() {
    use keyforge_site::i18n::Lang;
    let client = app().test().await;
    for (lang, needles) in [
        (
            Lang::Fr,
            [
                "coupée par défaut",
                "synchroniser avec icloud",
                "trousseau icloud, celui de votre compte apple",
                "la clé qui ouvre ce coffre",
                "plus dans la secure enclave",
                "de bout en bout",
                "sont effacés d'icloud",
                "pour tous les appareils de votre compte",
                "vers l'app mots de passe d'apple",
            ],
        ),
        (
            Lang::En,
            [
                "off by default",
                "synchroniser avec icloud",
                "icloud keychain, the one of your own apple account",
                "the key that opens this vault",
                "no longer in the secure enclave",
                "end to end",
                "are erased from icloud",
                "to every device of your account",
                "to apple's passwords app",
            ],
        ),
    ] {
        let path = Route::new(lang, PageKind::Privacy).path();
        let html = client.get(&path).await.text();
        assert!(html.contains(r#"id="icloud""#), "{path}");
        let text = plain(&visible_text(&html));
        for needle in needles {
            assert!(text.contains(needle), "{path} : {needle}");
        }
    }
}

#[tokio::test]
async fn the_home_page_has_its_islands_and_sections() {
    let client = app().test().await;
    let html = client.get("/fr/").await.text();
    for needle in [
        r#"id="features""#,
        r#"id="generator""#,
        r#"id="analyzer""#,
        r#"id="brocolis""#,
        r#"id="quantum""#,
        "ML-KEM-768",
        "Brocolis 🥦",
        r#"id="security""#,
        r#"id="screens""#,
        r#"id="faq""#,
        r#"id="download""#,
        "SoftwareApplication",
        "KeyForge · Forgez des clés incassables",
    ] {
        assert!(html.contains(needle), "{needle}");
    }
    let en = client.get("/en/").await.text();
    assert!(en.contains("KeyForge · Forge unbreakable keys"));
}

#[tokio::test]
async fn root_redirects_by_language() {
    let client = app().test().await;
    let res = client
        .get("/")
        .header("accept-language", "en-GB,en;q=0.9")
        .await;
    assert_eq!(res.status(), 302);
    assert_eq!(res.header("location"), Some("/en/"));
    let res = client.get("/").await;
    assert_eq!(res.header("location"), Some("/fr/"));
    // Sans « / » final : redirection permanente.
    assert_eq!(client.get("/fr/securite").await.status(), 301);
}

#[tokio::test]
async fn unknown_pages_are_404_in_the_right_language() {
    let client = app().test().await;
    let res = client.get("/en/nowhere/").await;
    assert_eq!(res.status(), 404);
    assert!(
        res.text()
            .contains("<title>Page not found · KeyForge</title>")
    );
    let res = client.get("/nimporte/quoi").await;
    assert_eq!(res.status(), 404);
}

#[tokio::test]
async fn pwa_sitemap_robots_and_health() {
    let client = app().test().await;
    let manifest = client.get("/fr/manifest.webmanifest").await;
    assert_eq!(manifest.status(), 200);
    let json = manifest.text();
    assert!(json.contains("KeyForge") && json.contains("/fr/") && json.contains("maskable"));
    assert_eq!(client.get("/sw.js").await.status(), 200);
    let sitemap = client.get("/sitemap.xml").await.text();
    assert_eq!(sitemap.matches("<url>").count(), Route::all().count());
    assert!(sitemap.contains(&Route::new(keyforge_site::i18n::Lang::En, PageKind::Privacy).path()));
    assert!(client.get("/robots.txt").await.text().contains("Sitemap:"));
    assert_eq!(client.get("/health").await.status(), 200);
    for file in [
        "/site.css",
        "/assets/logo.svg",
        "/assets/og-image.png",
        "/icons/icon-512.png",
    ] {
        assert_eq!(client.get(file).await.status(), 200, "{file}");
    }
}

/// L'intérieur de `<main>`, sans la ligne « Mis à jour le… » commune aux pages de contenu.
fn main_text(html: &str) -> String {
    let start = html.find("<main").expect("<main>");
    let end = html.find("</main>").expect("</main>");
    visible_text(&html[start..end])
        .lines()
        .filter(|l| !l.starts_with("Mis à jour le") && !l.starts_with("Updated on"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Les lignes de la feuille de route d'une page : (ancre, état), dans l'ordre.
fn roadmap_rows(html: &str) -> Vec<(String, String)> {
    let attr = |tag: &str, name: &str| {
        let rest = tag.split(&format!(" {name}=\"")).nth(1)?;
        Some(rest.split('"').next()?.to_owned())
    };
    html.split("<li")
        .skip(1)
        .filter_map(|li| {
            let tag = li.split('>').next()?;
            Some((attr(tag, "id")?, attr(tag, "data-state")?))
        })
        .collect()
}

/// La feuille de route montre les mêmes lignes, aux mêmes états, dans les deux langues :
/// celles de `ROADMAP`, chacune sous le mot de son état.
#[tokio::test]
async fn the_roadmap_is_the_same_in_both_languages() {
    use keyforge_site::i18n::Lang;
    use keyforge_site::server::roadmap::{ROADMAP, STEPS, State};
    let expected: Vec<_> = State::ALL
        .into_iter()
        .flat_map(|s| ROADMAP.iter().filter(move |e| e.state == s))
        .map(|e| (e.id.to_owned(), e.state.code().to_owned()))
        .collect();
    let client = app().test().await;
    for (lang, path, title) in [
        (Lang::Fr, "/fr/feuille-de-route/", "Feuille de route"),
        (Lang::En, "/en/roadmap/", "Roadmap"),
    ] {
        assert_eq!(Route::new(lang, PageKind::Roadmap).path(), path);
        let res = client.get(path).await;
        assert_eq!(res.status(), 200, "{path}");
        let html = res.text();
        assert!(html.contains(&format!("<title>{title} · KeyForge</title>")));
        for l in ["fr", "en"] {
            assert!(html.contains(&format!(r#"hreflang="{l}""#)), "{path} : {l}");
        }
        assert_eq!(roadmap_rows(&html), expected, "{path}");
        let text = plain(&main_text(&html));
        for state in State::ALL {
            // Une fois dans la légende, puis une fois par ligne au moins.
            let label = plain(state.label(lang));
            let rows = ROADMAP.iter().filter(|e| e.state == state).count();
            assert!(text.matches(&label).count() > rows, "{path} : {label}");
        }
        for (fr, en) in ROADMAP
            .iter()
            .flat_map(|e| [e.title, e.text])
            .chain(STEPS.iter().flat_map(|s| [s.title, s.text]))
        {
            let needle = plain(lang.t(fr, en));
            assert!(text.contains(&needle), "{path} : {needle}");
        }
    }
}

/// On trouve la feuille de route depuis chaque page (pied de page), depuis les nouveautés
/// et dans le plan du site.
#[tokio::test]
async fn the_roadmap_is_linked() {
    let client = app().test().await;
    for route in Route::all() {
        let html = client.get(&route.path()).await.text();
        let link = format!(
            r#"href="{}""#,
            Route::new(route.lang, PageKind::Roadmap).path()
        );
        let (page, footer) = html
            .split_once("class=\"footer\"")
            .expect("un pied de page");
        assert!(footer.contains(&link), "{}", route.path());
        if route.page == PageKind::Changelog {
            assert!(page.contains(&link), "{}", route.path());
        }
    }
    let sitemap = client.get("/sitemap.xml").await.text();
    for path in ["/fr/feuille-de-route/", "/en/roadmap/"] {
        assert!(sitemap.contains(&format!("{path}</loc>")), "{path}");
    }
}

/// La feuille de route ne promet aucune date, et le dit.
#[tokio::test]
async fn the_roadmap_promises_no_date() {
    const DATES: [&str; 42] = [
        "janvier",
        "février",
        "mars",
        "avril",
        "mai",
        "juin",
        "juillet",
        "août",
        "septembre",
        "octobre",
        "novembre",
        "décembre",
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
        "printemps",
        "été",
        "automne",
        "hiver",
        "spring",
        "summer",
        "autumn",
        "winter",
        "trimestre",
        "semestre",
        "quarter",
        "semaine",
        "semaines",
        "week",
        "weeks",
        "mois",
        "month",
        "months",
    ];
    /// Le premier mot qui date une phrase : une année, un mois, une saison, un délai. « may »
    /// (« the order may change ») et « été » (« n'a pas été ») servent aussi à autre chose.
    fn dated(text: &str) -> Option<String> {
        let text = plain(text)
            .replace("may change", "")
            .replace("pas encore été", "");
        text.split(|c: char| !c.is_alphanumeric())
            .find(|w| {
                let year = w.len() == 4 && w.starts_with("20") && w.parse::<u16>().is_ok();
                year || DATES.contains(w)
            })
            .map(str::to_owned)
    }
    assert_eq!(dated("Sortie en mars.").as_deref(), Some("mars"));
    assert_eq!(dated("Out in 2027").as_deref(), Some("2027"));

    let client = app().test().await;
    for (path, promise) in [
        ("/fr/feuille-de-route/", "ne promet aucune date"),
        ("/en/roadmap/", "promises no dates"),
    ] {
        let html = client.get(path).await.text();
        let text = main_text(&html);
        assert_eq!(dated(&text), None, "{path}");
        assert!(plain(&text).contains(promise), "{path}");
        let head = html.split("</head>").next().unwrap_or_default();
        for content in head.split("content=\"").skip(1) {
            assert_eq!(dated(content.split('"').next().unwrap_or_default()), None);
        }
    }
}
