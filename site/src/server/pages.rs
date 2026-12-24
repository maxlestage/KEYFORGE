//! Les pages, rendues par le serveur : la mise en page commune (navigation, menu
//! mobile, footer, curseur, introduction), l'accueil et ses sections. Les autres pages
//! sont dans [`super::docs`].

use std::sync::OnceLock;

use paquets::prelude::*;

use crate::forge::{self, Mode, Options, Xorshift};
use crate::i18n::Lang;
use crate::icons::{icon, logo};
use crate::islands;
use crate::routes::{PageKind, Route};

/// L'auteur et le dépôt, repris dans le footer, les mentions et les données structurées.
pub const AUTHOR: &str = "Maxime Nathan Lestage";
pub const REPO: &str = "https://github.com/maxlestage/KEYFORGE";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const YEAR: &str = "2026";

pub struct Ctx {
    pub route: Route,
    /// L'adresse publique, pour les URL absolues (canonique, Open Graph).
    pub origin: String,
    /// L'introduction animée (accueil).
    pub intro: bool,
}

impl Ctx {
    pub fn lang(&self) -> Lang {
        self.route.lang
    }

    pub fn t(&self, fr: &'static str, en: &'static str) -> &'static str {
        self.route.lang.t(fr, en)
    }

    /// Le lien d'une page dans la langue courante.
    pub fn href(&self, page: PageKind) -> String {
        Route::new(self.lang(), page).path()
    }

    /// Une ancre de l'accueil.
    pub fn home(&self, anchor: &str) -> String {
        let home = self.href(PageKind::Home);
        if anchor.is_empty() {
            home
        } else {
            format!("{home}#{anchor}")
        }
    }
}

/// Le petit hash de `public/site.css`, pour `?v=` dans son lien.
fn css_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        let bytes = std::fs::read("public/site.css").unwrap_or_default();
        let h = bytes.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
            (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
        });
        format!("{h:016x}")[..10].to_owned()
    })
}

// ----- Briques ---------------------------------------------------------------------------

/// Un titre dont les mots montent un par un quand il apparaît.
pub fn split(tag: fn() -> Element, text: &str) -> Element {
    let mut nodes: Vec<Node> = Vec::new();
    for (i, word) in text.split(' ').enumerate() {
        if i > 0 {
            nodes.push(paquets::prelude::text(" "));
        }
        nodes.push(
            span()
                .class("w")
                .style(format!("--i:{i}"))
                .child(span().text(word.to_owned()))
                .into(),
        );
    }
    tag().class("split").attr("data-reveal", "").children(nodes)
}

/// Le petit libellé au-dessus d'un titre de section.
pub fn eyebrow(text: &'static str) -> Element {
    p().class("eyebrow")
        .attr("data-reveal", "")
        .child(span().class("eyebrow__dot"))
        .child(span().text(text))
}

pub fn section_head(kicker: &'static str, title: &'static str, lead: &'static str) -> Element {
    div()
        .class("section-head")
        .child(eyebrow(kicker))
        .child(split(h2, title))
        .child(
            p().class("lead")
                .attr("data-reveal", "")
                .style("--d:2")
                .text(lead),
        )
}

/// Un lien dont le texte roule au survol (chaque lettre décalée).
///
/// Le texte lisible par les lecteurs d'écran est un vrai texte, masqué à l'écran :
/// `aria-label` est interdit sur un `<span>` sans rôle (ARIA 1.2) et certains lecteurs
/// d'écran l'ignorent, ce qui laisserait le lien sans nom.
pub fn roll(text: &'static str) -> Element {
    span()
        .class("roll")
        .child(span().class("sr-only").text(text))
        .child(
            span()
                .class("roll__in")
                .attr("aria-hidden", "true")
                .children(text.chars().enumerate().map(|(i, c)| {
                    span()
                        .style(format!("--i:{i}"))
                        .attr("data-c", c.to_string())
                        .text(if c == ' ' {
                            "\u{a0}".to_string()
                        } else {
                            c.to_string()
                        })
                })),
        )
}

/// Un secret d'exemple, toujours le même pour une graine (rendu par le serveur, puis
/// remplacé dans le navigateur par de vrais tirages).
fn sample(mode: Mode, length: u32, seed: u64) -> String {
    forge::generate(
        &Options {
            mode,
            length,
            ..Options::default()
        },
        &mut Xorshift(seed),
    )
}

fn button_link(class: &'static str, href: String, text: &'static str, ic: &'static str) -> Element {
    a().class(class)
        .href(href)
        .attr("data-magnetic", "")
        .child(span().class("btn__label").text(text))
        .child(icon(ic))
}

// ----- Mise en page ----------------------------------------------------------------------

/// La page autour de `content` : balises de tête, navigation, footer, curseur.
pub fn layout(ctx: &Ctx, title: &str, description: &str, content: Element) -> Page {
    let lang = ctx.lang();
    let route = ctx.route;
    let mut seo = Seo::new()
        .site_name("KeyForge")
        .base_url(ctx.origin.clone())
        .image("/assets/og-image.png")
        .meta_property("og:image:width", "1200")
        .meta_property("og:image:height", "630")
        .meta_property(
            "og:image:alt",
            ctx.t(
                "KeyForge\u{a0}: forgez des clés incassables.",
                "KeyForge: forge unbreakable keys.",
            ),
        )
        .og_type("website")
        .locale(lang.locale())
        .meta_name("author", AUTHOR);
    if route.page == PageKind::NotFound {
        seo = seo.noindex(true);
    } else {
        seo = seo.canonical(route.path());
        for l in Lang::ALL {
            seo = seo.alternate(l.code(), route.with_lang(l).path());
        }
        seo = seo.alternate("x-default", route.with_lang(Lang::Fr).path());
    }
    if route.page == PageKind::Home {
        seo = seo.json_ld(format!(
            r#"{{"@context":"https://schema.org","@type":"SoftwareApplication","name":"KeyForge","operatingSystem":"iOS 17+","applicationCategory":"SecurityApplication","description":"{}","author":{{"@type":"Person","name":"{AUTHOR}"}},"url":"{}{}"}}"#,
            description.replace('"', "'"),
            ctx.origin,
            route.path()
        ));
    }
    let head = r##"<meta name="color-scheme" content="dark light"/><link rel="icon" href="/assets/logo.svg" type="image/svg+xml"/><link rel="icon" href="/icons/favicon-32.png" sizes="32x32" type="image/png"/>"##;
    let mut site = div()
        .class("site")
        .child(
            a().class("skip")
                .href("#main")
                .text(ctx.t("Aller au contenu", "Skip to content")),
        )
        .child(div().class("progress").attr("aria-hidden", "true"));
    if ctx.intro {
        site = site.child(loader(ctx));
    }
    site = site
        .child(cursor())
        .child(navbar(ctx))
        .child(menu(ctx))
        .child(content.id("main"))
        .child(site_footer(ctx))
        .child(div().class("grain").attr("aria-hidden", "true"));
    Page::new(title.to_owned())
        .lang(lang.code())
        .description(description.to_owned())
        .seo(seo)
        .plain()
        .view_transitions()
        .prefetch(Prefetch::Hover)
        .stylesheet(format!("/site.css?v={}", css_version()))
        .head(head)
        .body(site)
}

/// L'introduction : la clé se dessine, l'étincelle jaillit, un rideau s'ouvre.
fn loader(ctx: &Ctx) -> Element {
    div()
        .class("loader")
        .attr("aria-hidden", "true")
        .child(
            div()
                .class("loader__inner")
                .child(div().class("loader__logo").child(logo("intro")))
                .child(
                    div().class("loader__word").children(
                        "KEYFORGE"
                            .chars()
                            .enumerate()
                            .map(|(i, c)| span().style(format!("--i:{i}")).text(c.to_string())),
                    ),
                )
                .child(div().class("loader__bar").child(span()))
                .child(
                    p().class("loader__label")
                        .text(ctx.t("Chauffe de la forge", "Heating the forge")),
                ),
        )
        .child(div().class("loader__percent").text("  0%"))
        .child(div().class("loader__curtain"))
}

fn cursor() -> Element {
    div()
        .class("cursor")
        .attr("aria-hidden", "true")
        .child(div().class("cursor__dot"))
        .child(div().class("cursor__ring").child(span()))
}

/// Les liens principaux : (ancre de l'accueil ou page, texte).
fn nav_links(ctx: &Ctx) -> Vec<(String, &'static str)> {
    vec![
        (ctx.home("features"), ctx.t("Fonctionnalités", "Features")),
        (ctx.home("generator"), ctx.t("Générateur", "Generator")),
        (ctx.href(PageKind::Security), ctx.t("Sécurité", "Security")),
        (ctx.href(PageKind::Guide), ctx.t("Guide", "Guide")),
        (ctx.href(PageKind::Help), ctx.t("Aide", "Help")),
    ]
}

fn lang_switch(ctx: &Ctx) -> Element {
    let other = ctx.lang().other();
    a().class("lang-switch")
        .href(ctx.route.with_lang(other).path())
        .attr("hreflang", other.code())
        .attr("lang", other.code())
        .attr("aria-label", other.name())
        .attr("data-cursor", other.name())
        .child(icon("globe"))
        .child(span().text(other.code().to_uppercase()))
}

fn navbar(ctx: &Ctx) -> Element {
    header()
        .class("nav")
        .child(
            a().class("nav__brand")
                .href(ctx.home(""))
                .attr("aria-label", ctx.t("KeyForge, accueil", "KeyForge, home"))
                .child(logo("nav"))
                .child(span().class("nav__name").text("KeyForge")),
        )
        .child(
            nav()
                .class("nav__links")
                .attr(
                    "aria-label",
                    ctx.t("Navigation principale", "Main navigation"),
                )
                .children(
                    nav_links(ctx)
                        .into_iter()
                        .map(|(href, text)| a().class("nav__link").href(href).child(roll(text))),
                ),
        )
        .child(
            div()
                .class("nav__tools")
                .child(lang_switch(ctx))
                .child(island("theme", ctx.lang().code(), islands::theme))
                .child(
                    a().class("btn btn--primary btn--sm nav__cta")
                        .href(ctx.home("download"))
                        .attr("data-magnetic", "")
                        .child(icon("apple"))
                        .child(span().text(ctx.t("Télécharger", "Download"))),
                )
                .child(
                    button()
                        .class("nav__burger")
                        .attr("type", "button")
                        .attr("data-toggle-menu", "")
                        .attr("aria-label", ctx.t("Menu", "Menu"))
                        .attr("aria-controls", "menu")
                        .attr("aria-expanded", "false")
                        .child(span())
                        .child(span())
                        .child(span()),
                ),
        )
}

/// Le menu plein écran des petits écrans.
fn menu(ctx: &Ctx) -> Element {
    div()
        .class("menu")
        .id("menu")
        .child(div().class("menu__bg"))
        .child(
            nav()
                .class("menu__links")
                .attr("aria-label", ctx.t("Menu", "Menu"))
                .children(
                    nav_links(ctx)
                        .into_iter()
                        .chain([(ctx.home("download"), ctx.t("Télécharger", "Download"))])
                        .enumerate()
                        .map(|(i, (href, text))| {
                            a().href(href)
                                .style(format!("--i:{i}"))
                                .child(span().class("menu__num").text(format!("0{}", i + 1)))
                                .child(span().text(text))
                        }),
                ),
        )
        .child(
            div().class("menu__foot").child(lang_switch(ctx)).child(
                p().class("muted")
                    .text(ctx.t("Forgez des clés incassables.", "Forge unbreakable keys.")),
            ),
        )
}

// ----- Footer ----------------------------------------------------------------------------

fn footer_col(title: &'static str, links: Vec<(String, &'static str, &'static str)>) -> Element {
    div()
        .class("fcol")
        .attr("data-reveal", "")
        .child(h3().class("fcol__title").text(title))
        .child(ul().children(links.into_iter().map(|(href, text, ic)| {
            let external = href.starts_with("http");
            let link = a()
                .class("flink")
                .href(href)
                .child(icon(ic))
                .child(span().text(text))
                .child(
                    span()
                        .class("flink__arrow")
                        .text(if external { "↗" } else { "→" }),
                );
            li().child(if external {
                link.attr("target", "_blank").attr("rel", "noopener")
            } else {
                link
            })
        })))
}

fn site_footer(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let words = [
        t("Mots de passe", "Passwords"),
        t("Phrases de passe", "Passphrases"),
        t("Codes PIN", "PIN codes"),
        "Face ID",
        "Passkeys",
        t("Documents", "Documents"),
        t("Hors ligne", "Offline"),
        t("Sans compte", "No account"),
        t("Sans traqueur", "No trackers"),
    ];
    footer()
        .class("footer")
        // Le bandeau qui défile.
        .child(
            div().class("footer__marquee").attr("aria-hidden", "true").child(
                div().class("marquee marquee--slow").child(
                    div().class("marquee__track").children((0..2).map(move |_| {
                        div().class("marquee__group").children(words.iter().map(|w| {
                            span().class("marquee__item").child(icon("spark")).child(span().text(*w))
                        }))
                    })),
                ),
            ),
        )
        // L'appel à rester informé.
        .child(
            div()
                .class("footer__cta wrap")
                .attr("data-reveal", "")
                .child(
                    div()
                        .child(h2().class("footer__cta-title").text(t(
                            "Restez au courant des nouvelles versions.",
                            "Hear about new versions first.",
                        )))
                        .child(p().class("muted").text(t(
                            "Pas de newsletter, pas d'e-mail à donner\u{a0}: abonnez-vous au flux des versions avec votre lecteur RSS, ou suivez le dépôt.",
                            "No newsletter, no e-mail to give away: subscribe to the releases feed in your RSS reader, or watch the repository.",
                        ))),
                )
                .child(
                    div()
                        .class("row")
                        .child(button_link(
                            "btn btn--primary",
                            format!("{REPO}/releases.atom"),
                            t("Flux RSS des versions", "Releases RSS feed"),
                            "rss",
                        ))
                        .child(button_link(
                            "btn btn--ghost",
                            ctx.href(PageKind::Changelog),
                            t("Voir les nouveautés", "See what's new"),
                            "arrow",
                        )),
                ),
        )
        .child(
            div()
                .class("footer__grid wrap")
                // La marque.
                .child(
                    div()
                        .class("fbrand")
                        .attr("data-reveal", "")
                        .child(
                            a().class("fbrand__logo")
                                .href(ctx.home(""))
                                .child(logo("footer"))
                                .child(span().text("KeyForge")),
                        )
                        .child(p().class("muted").text(t(
                            "Pour iPhone et iPad\u{a0}: vos mots de passe, passkeys, documents et clés, forgés et gardés derrière Face ID, sans compte ni serveur KeyForge.",
                            "For iPhone and iPad: your passwords, passkeys, documents and keys, forged and kept behind Face ID, with no KeyForge account or server.",
                        )))
                        .child(
                            a().class("store")
                                .href(ctx.home("download"))
                                .attr("data-magnetic", "")
                                .child(icon("apple"))
                                .child(
                                    span()
                                        .child(small().text(t("Bientôt sur", "Coming soon to the")))
                                        .child(strong().text("App Store")),
                                ),
                        )
                        .child(island("pwa", ctx.lang().code(), islands::pwa))
                        .child(
                            div()
                                .class("socials")
                                .child(
                                    a().class("social")
                                        .href(REPO)
                                        .attr("target", "_blank")
                                        .attr("rel", "noopener")
                                        .attr("aria-label", "GitHub")
                                        .attr("data-cursor", "GitHub")
                                        .child(icon("github")),
                                )
                                .child(
                                    a().class("social")
                                        .href(format!("{REPO}/releases.atom"))
                                        .attr("aria-label", "RSS")
                                        .attr("data-cursor", "RSS")
                                        .child(icon("rss")),
                                )
                                .child(
                                    a().class("social")
                                        .href(format!("{REPO}/issues"))
                                        .attr("target", "_blank")
                                        .attr("rel", "noopener")
                                        .attr("aria-label", t("Signaler un problème", "Report an issue"))
                                        .attr("data-cursor", t("Écrire", "Write"))
                                        .child(icon("mail")),
                                ),
                        ),
                )
                .child(footer_col(
                    t("Produit", "Product"),
                    vec![
                        (ctx.home("features"), t("Fonctionnalités", "Features"), "sparkles"),
                        (ctx.home("generator"), t("Générateur en ligne", "Online generator"), "dice"),
                        (ctx.home("analyzer"), t("Testeur de robustesse", "Strength tester"), "gauge"),
                        (ctx.home("quantum"), t("Échange post-quantique", "Post-quantum exchange"), "shield"),
                        (ctx.home("brocolis"), t("Scelleur à phrase", "Passphrase sealer"), "lock"),
                        (ctx.home("screens"), t("Aperçu de l'app", "App preview"), "phone"),
                        (ctx.home("download"), t("Télécharger", "Download"), "download"),
                        (ctx.href(PageKind::Changelog), t("Nouveautés", "What's new"), "bolt"),
                        (ctx.href(PageKind::Roadmap), PageKind::Roadmap.label(ctx.lang()), "route"),
                    ],
                ))
                .child(footer_col(
                    t("Ressources", "Resources"),
                    vec![
                        (ctx.href(PageKind::Security), t("Modèle de sécurité", "Security model"), "shield"),
                        (ctx.href(PageKind::Guide), t("Guide des mots de passe", "Password guide"), "book"),
                        (ctx.home("faq"), t("Questions fréquentes", "FAQ"), "help"),
                        (ctx.href(PageKind::Press), t("Kit presse", "Press kit"), "news"),
                        ("/sitemap.xml".into(), t("Plan du site", "Sitemap"), "map"),
                    ],
                ))
                .child(footer_col(
                    t("Assistance", "Support"),
                    vec![
                        (ctx.href(PageKind::Help), t("Centre d'aide", "Help center"), "lifebuoy"),
                        (format!("{REPO}/issues/new"), t("Signaler un problème", "Report a bug"), "mail"),
                        (format!("{REPO}/security"), t("Signaler une faille", "Report a vulnerability"), "shield"),
                        (REPO.into(), t("Code source", "Source code"), "github"),
                        (BROCOLIS.into(), t("Chiffrement\u{a0}: brocolis", "Encryption: brocolis"), "shield"),
                        (format!("{REPO}/releases"), t("Versions", "Releases"), "layers"),
                    ],
                ))
                .child(footer_col(
                    t("Légal", "Legal"),
                    vec![
                        (ctx.href(PageKind::Privacy), t("Confidentialité", "Privacy"), "eyeoff"),
                        (ctx.href(PageKind::Terms), t("Conditions d'utilisation", "Terms of use"), "file"),
                        (ctx.href(PageKind::Legal), t("Mentions légales", "Legal notice"), "scale"),
                        (ctx.href(PageKind::Privacy) + "#cookies", t("Cookies\u{a0}: aucun", "Cookies: none"), "cookie"),
                        (ctx.href(PageKind::Accessibility), t("Accessibilité", "Accessibility"), "access"),
                    ],
                )),
        )
        // Les garanties, en une ligne.
        .child(
            ul().class("footer__badges wrap").attr("data-reveal", "").children(
                [
                    ("offline", t("100 % hors ligne", "100% offline")),
                    ("eyeoff", t("Zéro traqueur", "Zero trackers")),
                    ("cookie", t("Zéro cookie", "Zero cookies")),
                    ("faceid", "Face ID & Touch ID"),
                    ("lock", "Secure Enclave"),
                    ("shield", t("Post-quantique · Brocolis 🥦", "Post-quantum · Brocolis 🥦")),
                    ("bolt", t("Rust · WebAssembly", "Rust · WebAssembly")),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (ic, text))| {
                    li().style(format!("--i:{i}")).child(icon(ic)).child(span().text(text))
                }),
            ),
        )
        // Le grand mot-symbole.
        .child(
            div()
                .class("footer__word")
                .attr("aria-hidden", "true")
                .attr("data-reveal", "")
                .children("KEYFORGE".chars().enumerate().map(|(i, c)| {
                    span().style(format!("--i:{i}")).text(c.to_string())
                })),
        )
        // La dernière ligne.
        .child(
            div()
                .class("footer__bottom wrap")
                .child(
                    p().child(span().text(format!("© {YEAR} {AUTHOR}. ")))
                        .child(span().text(t("Tous droits réservés.", "All rights reserved."))),
                )
                .child(
                    p().class("made")
                        .child(span().text(t("Fait avec ", "Made with ")))
                        .child(
                            a().href("https://github.com/maxlestage/Paquets")
                                .attr("target", "_blank")
                                .attr("rel", "noopener")
                                .text("Paquets 📦"),
                        )
                        .child(span().text(t(", chiffré par ", ", encrypted by ")))
                        .child(
                            a().href(BROCOLIS)
                                .attr("target", "_blank")
                                .attr("rel", "noopener")
                                .text("Brocolis 🥦"),
                        )
                        .child(span().text(t(", en Rust et WebAssembly · site v", ", in Rust and WebAssembly · site v")))
                        .child(span().text(VERSION)),
                )
                .child(
                    div()
                        .class("footer__end")
                        .child(lang_switch(ctx))
                        .child(
                            a().class("totop")
                                .href("#main")
                                .attr("data-top", "")
                                .attr("aria-label", t("Haut de page", "Back to top"))
                                .attr("data-cursor", t("Haut", "Top"))
                                .child(span().class("totop__ring").html(r#"<svg viewBox="0 0 48 48" aria-hidden="true"><circle cx="24" cy="24" r="21" pathLength="1"/></svg>"#))
                                .child(icon("up")),
                        ),
                ),
        )
}

// ----- Accueil ---------------------------------------------------------------------------

fn hero(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let words = t(
        "incassables.|uniques.|mémorables.|à votre image.",
        "unbreakable.|unique.|memorable.|truly yours.",
    );
    let first = words.split('|').next().unwrap_or_default();
    section()
        .class("hero")
        .child(
            div()
                .class("hero__bg")
                .attr("aria-hidden", "true")
                .child(div().class("hero__grid"))
                .child(div().class("blob blob--a").attr("data-speed", "0.12"))
                .child(div().class("blob blob--b").attr("data-speed", "-0.08"))
                .child(div().class("blob blob--c").attr("data-speed", "0.05"))
                .child(canvas().class("embers").attr("data-count", "80"))
                .child(div().class("hero__rays")),
        )
        .child(
            div()
                .class("hero__inner wrap")
                .child(
                    div()
                        .class("hero__copy")
                        .child(
                            a().class("pill")
                                .href(ctx.href(PageKind::Changelog))
                                .attr("data-reveal", "")
                                .child(span().class("pill__tag").text(t("Nouveau", "New")))
                                .child(span().text(t("KeyForge 2, refait à neuf", "KeyForge 2, rebuilt from scratch")))
                                .child(icon("arrow")),
                        )
                        .child(
                            h1().class("hero__title")
                                .child(split(span, t("Forgez des clés", "Forge keys")).class("hero__line"))
                                .child(
                                    span()
                                        .class("hero__line type")
                                        .attr("data-words", words)
                                        .child(span().class("type__text grad").text(first))
                                        .child(span().class("type__caret").attr("aria-hidden", "true")),
                                ),
                        )
                        .child(p().class("hero__lead").attr("data-reveal", "").style("--d:3").text(t(
                            "KeyForge forge vos mots de passe, puis les garde avec vos passkeys, vos codes, vos documents et vos clés dans un coffre chiffré, derrière Face ID. Et ce que vous partagez part chiffré en post-quantique, avec Brocolis 🥦. Sans compte, sans serveur, sans publicité.",
                            "KeyForge forges your passwords, then keeps them with your passkeys, codes, documents and keys in an encrypted vault, behind Face ID. And what you share leaves encrypted post-quantum, with Brocolis 🥦. No account, no server, no ads.",
                        )))
                        .child(
                            div()
                                .class("hero__actions")
                                .attr("data-reveal", "")
                                .style("--d:4")
                                .child(button_link(
                                    "btn btn--primary btn--lg",
                                    ctx.home("download"),
                                    t("Bientôt sur l'App Store", "Coming to the App Store"),
                                    "apple",
                                ))
                                .child(button_link(
                                    "btn btn--ghost btn--lg",
                                    ctx.home("generator"),
                                    t("Essayer le générateur", "Try the generator"),
                                    "arrow",
                                )),
                        )
                        .child(
                            div()
                                .class("ticker")
                                .attr("data-reveal", "")
                                .style("--d:5")
                                .child(span().class("ticker__label").child(span().class("pulse")).child(span().text(t(
                                    "Forgé à l'instant, dans votre navigateur",
                                    "Forged just now, in your browser",
                                ))))
                                .child(
                                    code()
                                        .class("ticker__value")
                                        .attr("data-scramble", "password")
                                        .attr("data-length", "22")
                                        .text(sample(Mode::Password, 22, 2026)),
                                ),
                        )
                        .child(
                            ul().class("hero__pills").attr("data-reveal", "").style("--d:6").children(
                                [
                                    ("shield", t("Post-quantique", "Post-quantum")),
                                    ("offline", t("100 % hors ligne", "100% offline")),
                                    ("faceid", "Face ID"),
                                    ("lock", "Secure Enclave"),
                                ]
                                .into_iter()
                                .map(|(ic, text)| li().child(icon(ic)).child(span().text(text))),
                            ),
                        ),
                )
                .child(div().class("hero__visual").attr("data-reveal", "").style("--d:2").child(phone(ctx))),
        )
        .child(
            a().class("scroll-hint")
                .href("#features")
                .attr("aria-label", t("Découvrir", "Discover"))
                .child(span().class("scroll-hint__mouse").child(span()))
                .child(span().text(t("Défiler", "Scroll"))),
        )
}

/// Les cinq onglets de l'app, le même ordre partout : icône, nom.
fn app_tabs(l: Lang, on: usize) -> Element {
    let tabs = [
        ("home", l.t("Accueil", "Home")),
        ("vault", l.t("Coffre", "Vault")),
        ("wand", l.t("Générer", "Generate")),
        ("wrench", l.t("Outils", "Tools")),
        ("gear", l.t("Réglages", "Settings")),
    ];
    div()
        .class("app-tabs")
        .children(tabs.into_iter().enumerate().map(|(i, (ic, name))| {
            span()
                .class("app-tab")
                .class(if i == on { "is-on" } else { "" })
                .child(icon(ic))
                .child(span().text(name))
        }))
}

/// Les neuf modes du générateur, sur trois rangées ; `step` est celui qui est allumé. La
/// maquette du héros joue les trois premiers.
fn app_modes(l: Lang, step: usize) -> Element {
    let modes = [
        l.t("Mot de passe", "Password"),
        l.t("Phrase", "Passphrase"),
        "PIN",
        l.t("Charabia", "Gibberish"),
        l.t("Clé d'API", "API key"),
        l.t("Jeton", "Token"),
        l.t("Secours", "Recovery"),
        "UUID",
        l.t("Modèle", "Template"),
    ];
    div()
        .class("app-seg")
        .attr("data-step", step.to_string())
        .child(span().class("app-seg__ink"))
        .children(modes.into_iter().map(|name| span().text(name)))
}

/// Le téléphone du héros (2D) : l'onglet « Générer » joue tout seul.
fn phone(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    // La force affichée est celle du secret de départ (16 caractères, tous les jeux) ;
    // dans le navigateur, elle suit chaque nouveau secret et le mode actif.
    let bits = Options {
        mode: Mode::Password,
        length: 16,
        ..Options::default()
    }
    .entropy();
    let action = |ic: &'static str, name: &'static str| {
        span()
            .class("app-act")
            .child(span().class("app-act__icon").child(icon(ic)))
            .child(span().text(name))
    };
    div()
        .class("phone-wrap")
        .child(
            div()
                .class("phone")
                .child(div().class("phone__island"))
                .child(
                    div()
                        .class("phone__screen")
                        .child(
                            div()
                                .class("app-bar")
                                .child(strong().text(t("Générateur", "Generator")))
                                .child(span().class("app-bar__lock").child(icon("lock"))),
                        )
                        .child(app_modes(ctx.lang(), 0))
                        .child(
                            div()
                                .class("app-card")
                                .child(
                                    p().class("app-secret")
                                        .attr("data-scramble", "cycle")
                                        .attr("data-length", "16")
                                        .text(sample(Mode::Password, 16, 7)),
                                )
                                .child(
                                    div()
                                        .class("app-meter")
                                        .attr(
                                            "data-rank",
                                            forge::Level::of(bits).rank().to_string(),
                                        )
                                        .children((0..5).map(|i| span().style(format!("--i:{i}")))),
                                )
                                .child(
                                    p().class("app-level")
                                        .child(strong().text(islands::level_label(
                                            ctx.lang(),
                                            forge::Level::of(bits),
                                        )))
                                        .child(span().text(format!(" · {bits:.0} bits"))),
                                ),
                        )
                        .child(
                            div()
                                .class("app-acts")
                                .child(action("copy", t("Copier", "Copy")))
                                .child(span().class("app-forge").child(icon("refresh")))
                                .child(action("tray", t("Enregistrer", "Save")))
                                .child(action("send", t("Envoyer", "Send"))),
                        )
                        .child(
                            div()
                                .class("app-row")
                                .child(span().text(t("Longueur", "Length")))
                                .child(div().class("app-slider").child(span())),
                        )
                        .child(
                            div().class("app-toggles").children(
                                ["A–Z", "a–z", "0–9", "!@#"].into_iter().enumerate().map(
                                    |(i, s)| {
                                        div()
                                            .class("app-toggle")
                                            .style(format!("--i:{i}"))
                                            .child(span().text(s))
                                            .child(span().class("app-switch"))
                                    },
                                ),
                            ),
                        )
                        .child(
                            div()
                                .class("app-history")
                                .child(small().text(t("Cette session", "This session")))
                                .children(
                                    [
                                        (sample(Mode::Passphrase, 3, 5), "33"),
                                        (sample(Mode::Pin, 6, 9), "20"),
                                    ]
                                    .into_iter()
                                    .enumerate()
                                    .map(
                                        |(i, (secret, bits))| {
                                            div()
                                                .class("app-history__row")
                                                .style(format!("--i:{i}"))
                                                .child(code().text(secret))
                                                .child(span().text(format!("{bits} bits")))
                                        },
                                    ),
                                ),
                        )
                        .child(div().class("app-toast").child(icon("check")).child(
                            span().text(t("Copié · effacé dans 30 s", "Copied · cleared in 30 s")),
                        ))
                        .child(app_tabs(ctx.lang(), 2)),
                ),
        )
        .child(
            div()
                .class("float float--a")
                .child(span().class("float__icon").child(icon("faceid")))
                .child(
                    span()
                        .child(strong().text("Face ID"))
                        .child(small().text(t("Coffre déverrouillé", "Vault unlocked"))),
                ),
        )
        .child(
            div()
                .class("float float--b")
                .child(
                    span()
                        .class("float__icon float__icon--gold")
                        .child(icon("shield")),
                )
                .child(
                    span()
                        .child(strong().text("128 bits"))
                        .child(small().text(t("Excellente", "Excellent"))),
                ),
        )
        .child(
            div()
                .class("float float--c")
                .child(
                    span()
                        .class("float__icon float__icon--violet")
                        .child(icon("offline")),
                )
                .child(
                    span()
                        .child(strong().text(t("Hors ligne", "Offline")))
                        .child(small().text(t("0 octet envoyé", "0 bytes sent"))),
                ),
        )
        .child(
            div()
                .class("phone-wrap__orbit")
                .attr("aria-hidden", "true")
                .children(
                    ["key", "lock", "spark", "shield"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, ic)| {
                            span()
                                .class("orbit__dot")
                                .style(format!("--i:{i}"))
                                .child(icon(ic))
                        }),
                ),
        )
}

fn marquee(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let row = |items: Vec<(&'static str, &'static str)>, reverse: bool| {
        div()
            .class(if reverse {
                "marquee marquee--reverse"
            } else {
                "marquee"
            })
            .child(div().class("marquee__track").children((0..2).map(move |_| {
                div()
                    .class("marquee__group")
                    .children(items.clone().into_iter().map(|(ic, text)| {
                        span()
                            .class("marquee__item")
                            .child(icon(ic))
                            .child(span().text(text))
                    }))
            })))
    };
    section()
        .class("band")
        .attr("aria-label", t("En bref", "At a glance"))
        .child(row(
            vec![
                ("key", t("Mots de passe sur mesure", "Custom passwords")),
                ("fingerprint", "Passkeys"),
                ("words", t("Phrases de passe", "Passphrases")),
                ("hash", t("Codes de validation", "Verification codes")),
                ("vault", t("Coffre chiffré", "Encrypted vault")),
                ("faceid", "Face ID · Touch ID"),
                ("gauge", t("Bilan de sécurité", "Security checkup")),
                ("file", t("Documents chiffrés", "Encrypted documents")),
            ],
            false,
        ))
        .child(row(
            vec![
                (
                    "clipboard",
                    t("Presse-papiers éphémère", "Self-clearing clipboard"),
                ),
                (
                    "lifebuoy",
                    t("Sauvegardes vérifiables", "Verifiable backups"),
                ),
                ("eyeoff", t("Aucun traqueur", "No trackers")),
                ("lock", t("Verrouillage automatique", "Auto-lock")),
                (
                    "braces",
                    t("Secrets de projets, .env", "Project secrets, .env"),
                ),
                (
                    "shield",
                    t("Post-quantique · ML-KEM-768", "Post-quantum · ML-KEM-768"),
                ),
                ("heart", t("Sans publicité", "No ads")),
            ],
            true,
        ))
}

fn stats(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let stat = |count: &'static str, suffix: &'static str, label: &'static str, i: usize| {
        div()
            .class("stat-card")
            .attr("data-reveal", "")
            .attr("data-spot", "")
            .style(format!("--d:{i}"))
            .child(
                strong()
                    .class("stat-card__num grad")
                    .attr("data-count", count)
                    .attr("data-suffix", suffix)
                    .text(format!("{count}{suffix}")),
            )
            .child(p().text(label))
    };
    section().class("stats wrap").child(
        div()
            .class("stats__grid")
            .child(stat(
                "1024",
                "",
                t(
                    "mots dans la liste des phrases de passe\u{a0}: 10 bits par mot",
                    "words in the passphrase list: 10 bits per word",
                ),
                0,
            ))
            .child(stat(
                "128",
                "",
                t(
                    "caractères au plus pour un mot de passe",
                    "characters at most for a password",
                ),
                1,
            ))
            .child(stat(
                "0",
                t(" octet", " bytes"),
                t(
                    "envoyé sur Internet par l'application",
                    "sent over the Internet by the app",
                ),
                2,
            ))
            .child(stat(
                "768",
                "",
                t(
                    "ML-KEM-768\u{a0}: le chiffrement post-quantique normalisé (FIPS 203), avec X25519",
                    "ML-KEM-768: the standardised post-quantum encryption (FIPS 203), with X25519",
                ),
                3,
            )),
    )
}

fn features(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let list: [(&str, &str, &str, &str); 8] = [
        (
            "wand",
            t("Neuf façons de forger", "Nine ways to forge"),
            t(
                "Mot de passe de 4 à 128 caractères, phrase de 3 à 20 mots, PIN, charabia, clé d'API, jeton, codes de secours, UUID ou modèle à vous. L'entropie est toujours affichée.",
                "A password of 4 to 128 characters, a passphrase of 3 to 20 words, a PIN, gibberish, an API key, a token, recovery codes, a UUID or your own template. The entropy is always shown.",
            ),
            "ember",
        ),
        (
            "vault",
            t("Un coffre pour tout", "One vault for everything"),
            t(
                "Identifiants, cartes, notes, codes, clés et documents, chacun chiffré à part. Une erreur\u{202f}? La corbeille garde trente jours, l'historique vingt versions.",
                "Logins, cards, notes, codes, keys and documents, each encrypted on its own. A mistake? The trash keeps thirty days, the history twenty versions.",
            ),
            "gold",
        ),
        (
            "faceid",
            t("Remplir sans taper", "Fill in without typing"),
            t(
                "Mots de passe, passkeys et codes de validation sont proposés dans Safari et vos apps, puis remplis après Face ID, Touch ID ou le code.",
                "Passwords, passkeys and verification codes are offered in Safari and your apps, then filled in after Face ID, Touch ID or the passcode.",
            ),
            "pink",
        ),
        (
            "gauge",
            t("Un bilan qui s'explique", "A checkup that explains itself"),
            t(
                "Un score sur 100 où chaque point perdu est expliqué\u{a0}: mot de passe faible, réutilisé, clé à renouveler, sauvegarde absente. Calculé hors ligne.",
                "A score out of 100 where every lost point is explained: weak or reused password, key due for renewal, missing backup. Computed offline.",
            ),
            "violet",
        ),
        (
            "lifebuoy",
            t("Des sauvegardes qu'on vérifie", "Backups you can verify"),
            t(
                "Un fichier chiffré sous votre phrase, relu en entier dès qu'il est écrit. Vérifiez-le quand vous voulez, et voyez son contenu avant de restaurer.",
                "A file encrypted under your passphrase, read back in full as soon as it is written. Verify it whenever you like, and see its content before restoring.",
            ),
            "ember",
        ),
        (
            "send",
            t("Partage post-quantique", "Post-quantum sharing"),
            t(
                "Un texte, une entrée ou un fichier, chiffrés pour un seul destinataire avec Brocolis 🥦\u{a0}: X25519 + ML-KEM-768. L'empreinte se compare de vive voix.",
                "A text, an entry or a file, encrypted for a single recipient with Brocolis 🥦: X25519 + ML-KEM-768. Fingerprints are compared out loud.",
            ),
            "gold",
        ),
        (
            "braces",
            t("Identités et projets", "Identities and projects"),
            t(
                "Clés SSH et de signature, certificats et leurs échéances. Et les secrets de vos projets, par environnement, avec import et export .env.",
                "SSH and signing keys, certificates and their expiry dates. And your projects' secrets, by environment, with .env import and export.",
            ),
            "pink",
        ),
        (
            "eyeoff",
            t("Discret, à votre mesure", "Discreet, on your terms"),
            t(
                "Trois niveaux de confidentialité règlent verrouillage, masquage et presse-papiers. Aucune requête réseau, aucun compte, aucune donnée collectée.",
                "Three privacy levels set locking, masking and the clipboard. No network request, no account, no data collected.",
            ),
            "violet",
        ),
    ];
    section()
        .class("section wrap")
        .id("features")
        .child(section_head(
            t("Fonctionnalités", "Features"),
            t("Tout ce qu'il faut pour des secrets solides.", "Everything you need for solid secrets."),
            t(
                "Forger, ranger, remplir, partager, sauvegarder\u{a0}: une seule app, qui fait tout sur votre appareil.",
                "Forge, store, fill in, share, back up: a single app that does it all on your device.",
            ),
        ))
        .child(div().class("features").children(list.into_iter().enumerate().map(
            |(i, (ic, title, body, tone))| {
                article()
                    .class(format!("feature feature--{tone}"))
                    .attr("data-reveal", "")
                    .attr("data-spot", "")
                    .style(format!("--d:{}", i % 4))
                    .child(span().class("feature__icon").child(icon(ic)))
                    .child(h3().text(title))
                    .child(p().text(body))
                    .child(span().class("feature__num").text(format!("0{}", i + 1)))
            },
        )))
}

fn steps(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let list = [
        (
            "dice",
            t("Réglez", "Tune"),
            t(
                "Choisissez l'un des neuf modes, ou un profil tout prêt. L'entropie et le niveau se mettent à jour à chaque geste.",
                "Pick one of the nine modes, or a ready-made profile. Entropy and level update with every move.",
            ),
        ),
        (
            "anvil",
            t("Forgez", "Forge"),
            t(
                "Un toucher, et le générateur cryptographique de l'iPhone forge un secret neuf, à copier, à envoyer ou à enregistrer.",
                "One tap, and the iPhone's cryptographic generator forges a fresh secret, to copy, send or save.",
            ),
        ),
        (
            "vault",
            t("Rangez", "Store"),
            t(
                "Enregistrez-le avec son site et son identifiant\u{a0}: KeyForge le proposera dans Safari et vos apps, après Face ID.",
                "Save it with its site and username: KeyForge will offer it in Safari and your apps, after Face ID.",
            ),
        ),
    ];
    section()
        .class("section wrap")
        .id("how")
        .child(section_head(
            t("Comment ça marche", "How it works"),
            t("Trois gestes, aucun compte.", "Three moves, no account."),
            t("Pas d'inscription, pas de mot de passe maître à inventer\u{a0}: votre iPhone est déjà la clé.", "No sign-up, no master password to invent: your iPhone already is the key."),
        ))
        .child(
            div()
                .class("steps")
                .attr("data-progress", "")
                .child(div().class("steps__track").attr("aria-hidden", "true").html(r#"<svg class="steps__line" viewBox="0 0 1000 40" preserveAspectRatio="none" aria-hidden="true"><path class="steps__path-bg" d="M20 20 C 260 -10, 420 50, 500 20 S 760 -10, 980 20" pathLength="1"/><path class="steps__path" d="M20 20 C 260 -10, 420 50, 500 20 S 760 -10, 980 20" pathLength="1"/></svg>"#))
                .children(list.into_iter().enumerate().map(|(i, (ic, title, body))| {
                    div()
                        .class("step")
                        .attr("data-reveal", "")
                        .style(format!("--d:{i}"))
                        .child(div().class("step__badge").child(icon(ic)).child(span().class("step__n").text(format!("{}", i + 1))))
                        .child(h3().text(title))
                        .child(p().text(body))
                })),
        )
}

fn generator_section(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    section()
        .class("section section--glow")
        .id("generator")
        .child(
            div()
                .class("wrap")
                .child(section_head(
                    t("Essayez-le ici", "Try it here"),
                    t("Forgez un secret dans votre navigateur.", "Forge a secret in your browser."),
                    t(
                        "Trois des neuf modes de l'app, avec les mêmes règles de tirage, en Rust compilé en WebAssembly. Le hasard vient de crypto.getRandomValues\u{a0}: rien ne quitte cet onglet.",
                        "Three of the app's nine modes, with the same drawing rules, in Rust compiled to WebAssembly. Randomness comes from crypto.getRandomValues: nothing leaves this tab.",
                    ),
                ))
                .child(
                    div()
                        .class("panel")
                        .attr("data-reveal", "")
                        .child(island("generator", ctx.lang().code(), islands::generator)),
                ),
        )
}

fn analyzer_section(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    section()
        .class("section wrap split-section")
        .id("analyzer")
        .child(
            div()
                .class("split-section__copy")
                .child(eyebrow(t("Testeur de robustesse", "Strength tester")))
                .child(split(h2, t("Votre mot de passe tient-il la route\u{202f}?", "Does your password hold up?")))
                .child(p().class("lead").attr("data-reveal", "").text(t(
                    "Tapez-le\u{a0}: l'analyse se fait ici, dans votre navigateur. Suites, répétitions, mots de passe les plus courants\u{a0}: ce qu'un attaquant essaie en premier. L'app fait de même, dans «\u{a0}Analyser un mot de passe\u{a0}».",
                    "Type it: the analysis runs here, in your browser. Runs, repeats, the most common passwords: what an attacker tries first. The app does the same, under “Analyser un mot de passe” (check a password).",
                )))
                .child(
                    ul().class("ticks").attr("data-reveal", "").children(
                        [
                            t("Rien n'est envoyé, rien n'est enregistré", "Nothing is sent, nothing is stored"),
                            t("Temps de cassage à 100 milliards d'essais par seconde", "Time to crack at 100 billion guesses per second"),
                            t("Des conseils concrets pour faire mieux", "Concrete tips to do better"),
                        ]
                        .into_iter()
                        .map(|s| li().child(icon("check")).child(span().text(s))),
                    ),
                ),
        )
        .child(
            div()
                .class("panel panel--tight")
                .attr("data-reveal", "")
                .style("--d:2")
                .child(island("analyzer", ctx.lang().code(), islands::analyzer)),
        )
}

pub const BROCOLIS: &str = "https://github.com/maxlestage/brocolis";

fn quantum_section(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let parts = [
        (
            "X25519 ×3",
            t(
                "Diffie-Hellman classique\u{a0}: identité, clé pré-signée, éphémère",
                "Classic Diffie-Hellman: identity, signed prekey, ephemeral",
            ),
        ),
        (
            "ML-KEM-768",
            t(
                "Encapsulation post-quantique (FIPS 203) vers la PQPK signée",
                "Post-quantum encapsulation (FIPS 203) to the signed PQPK",
            ),
        ),
        (
            "HKDF-SHA256",
            t(
                "Les deux mélangés\u{a0}: il faudrait casser X25519 et ML-KEM",
                "Both mixed: you'd have to break X25519 and ML-KEM",
            ),
        ),
        (
            "AES-256-GCM",
            t(
                "Message, en-têtes et identité de l'expéditeur chiffrés",
                "Message, headers and sender identity encrypted",
            ),
        ),
    ];
    section()
        .class("section section--glow quantum-section")
        .id("quantum")
        .child(
            div()
                .class("wrap")
                .child(section_head(
                    t("Post-quantique · Brocolis 🥦 v4", "Post-quantum · Brocolis 🥦 v4"),
                    t("Chiffré pour aujourd'hui, et pour l'ère quantique.", "Encrypted for today, and for the quantum era."),
                    t(
                        "Un ordinateur quantique casserait les échanges de clés classiques, et des messages enregistrés aujourd'hui pourraient être lus demain. KeyForge chiffre donc ce que vous partagez avec le protocole v4 de Brocolis 🥦\u{a0}: un échange hybride X25519 + ML-KEM-768, sûr tant que l'un des deux tient.",
                        "A quantum computer would break classic key exchanges, and messages recorded today could be read tomorrow. So KeyForge encrypts what you share with the Brocolis 🥦 v4 protocol: a hybrid X25519 + ML-KEM-768 exchange, safe as long as either one holds.",
                    ),
                ))
                .child(
                    div()
                        .class("hybrid")
                        .attr("data-reveal", "")
                        .attr("aria-hidden", "true")
                        .children(parts.into_iter().enumerate().flat_map(|(i, (name, body))| {
                            let card: Node = div()
                                .class("hybrid__part")
                                .style(format!("--i:{i}"))
                                .child(strong().class("grad").text(name))
                                .child(span().text(body))
                                .into();
                            let arrow: Option<Node> = (i < 3).then(|| {
                                span().class("hybrid__arrow").style(format!("--i:{i}")).child(icon("arrow")).into()
                            });
                            [Some(card), arrow].into_iter().flatten()
                        })),
                )
                .child(
                    div()
                        .class("split-section quantum-split")
                        .child(
                            div()
                                .class("split-section__copy")
                                .child(eyebrow(t("Essayez à deux", "Try it with someone")))
                                .child(split(h3, t("Donnez votre paquet, recevez des secrets.", "Hand out your bundle, receive secrets.")))
                                .child(
                                    ol().class("ticks qsteps").attr("data-reveal", "").children(
                                        [
                                            t("Votre identité post-quantique est créée dans cet onglet.", "Your post-quantum identity is created in this tab."),
                                            t("Envoyez votre paquet de clés publiques à quelqu'un (ou écrivez-vous à vous-même).", "Send your public key bundle to someone (or write to yourself)."),
                                            t("Il chiffre un secret pour vous\u{a0}: seul votre onglet peut l'ouvrir, une seule fois.", "They encrypt a secret for you: only your tab can open it, once."),
                                        ]
                                        .into_iter()
                                        .map(|s| li().child(icon("check")).child(span().text(s))),
                                    ),
                                )
                                .child(p().class("gen__hint").attr("data-reveal", "").text(t(
                                    "Les jetons [[BROCOLIS:v4:…]] sont ceux des apps Brocolis 🥦 et de l'app KeyForge\u{a0}: brocolis-proto, compilé en WebAssembly, fait tout le travail. Pour écrire à cet onglet depuis KeyForge 2, coupez «\u{a0}Continuer la conversation\u{a0}».",
                                    "The [[BROCOLIS:v4:…]] tokens are those of the Brocolis 🥦 apps and of the KeyForge app: brocolis-proto, compiled to WebAssembly, does all the work. To write to this tab from KeyForge 2, turn off “Continuer la conversation” (continue the conversation).",
                                )))
                                .child(
                                    a().class("btn btn--ghost")
                                        .href(BROCOLIS)
                                        .attr("target", "_blank")
                                        .attr("rel", "noopener")
                                        .attr("data-magnetic", "")
                                        .child(icon("github"))
                                        .child(span().text(t("Le dépôt brocolis", "The brocolis repository"))),
                                ),
                        )
                        .child(
                            div()
                                .class("panel panel--tight")
                                .attr("data-reveal", "")
                                .style("--d:2")
                                .child(island("quantum", ctx.lang().code(), islands::quantum)),
                        ),
                ),
        )
}

fn brocolis_section(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let steps = [
        (
            "words",
            t("Une phrase", "A passphrase"),
            t(
                "Argon2id, 64 Mio, 3 passes\u{a0}: chaque essai coûte cher à l'attaquant.",
                "Argon2id, 64 MiB, 3 passes: every guess is expensive for an attacker.",
            ),
        ),
        (
            "key",
            t("Une clé neuve", "A fresh key"),
            t(
                "32 octets tirés au hasard, protégés par la phrase\u{a0}: [[BROCOLIS-CLE:v2:…]].",
                "32 random bytes, protected by the passphrase: [[BROCOLIS-CLE:v2:…]].",
            ),
        ),
        (
            "lock",
            t("Un message v4", "A v4 message"),
            t(
                "Le texte, premier message du protocole v4 sous cette clé (en-têtes chiffrés, AES-256-GCM)\u{a0}: [[BROCOLIS:v4:…]].",
                "The text, first message of the v4 protocol under that key (encrypted headers, AES-256-GCM): [[BROCOLIS:v4:…]].",
            ),
        ),
    ];
    section()
        .class("section section--glow brocolis")
        .id("brocolis")
        .child(
            div()
                .class("wrap split-section split-section--flip")
                .child(
                    div()
                        .class("split-section__copy")
                        .child(eyebrow(t("Scelleur à phrase · v4", "Passphrase sealer · v4")))
                        .child(split(h2, t("Ou scellez-le sous une phrase.", "Or seal it under a passphrase.")))
                        .child(p().class("lead").attr("data-reveal", "").text(t(
                            "Sans destinataire, une phrase suffit\u{a0}: Argon2id protège une clé de 256 bits, et le texte part en message v4. Tout est symétrique sur 256 bits\u{a0}: un ordinateur quantique n'y gagne pas assez pour l'ouvrir. L'outil sert à sceller un texte ici, dans le navigateur\u{202f}; KeyForge 1 sauvegardait ainsi, KeyForge 2 a son propre fichier.",
                            "Without a recipient, a passphrase is enough: Argon2id protects a 256-bit key, and the text goes out as a v4 message. Everything is symmetric over 256 bits: a quantum computer does not gain enough to open it. This tool seals a text here, in the browser; KeyForge 1 backed up this way, KeyForge 2 has its own file.",
                        )))
                        .child(div().class("chain").children(steps.into_iter().enumerate().map(|(i, (ic, title, body))| {
                            div()
                                .class("chain__step")
                                .attr("data-reveal", "")
                                .style(format!("--d:{i}"))
                                .child(span().class("point__icon").child(icon(ic)))
                                .child(div().child(h3().text(title)).child(p().text(body)))
                        })))
                        .child(
                            a().class("btn btn--ghost")
                                .href(BROCOLIS)
                                .attr("target", "_blank")
                                .attr("rel", "noopener")
                                .attr("data-magnetic", "")
                                .child(icon("github"))
                                .child(span().text(t("Le dépôt brocolis", "The brocolis repository"))),
                        ),
                )
                .child(
                    div()
                        .class("panel panel--tight")
                        .attr("data-reveal", "")
                        .style("--d:2")
                        .child(island("sealer", ctx.lang().code(), islands::sealer)),
                ),
        )
}

fn security(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let points = [
        (
            "offline",
            t("Aucune connexion réseau", "No network connection"),
            t(
                "L'app ne contient aucun code réseau\u{a0}: elle n'envoie rien. La synchronisation iCloud, en option, est assurée par iOS.",
                "The app contains no networking code: it sends nothing. iCloud sync, which is optional, is handled by iOS.",
            ),
        ),
        (
            "lock",
            t("Chiffré entrée par entrée", "Encrypted entry by entry"),
            t(
                "Titre et site compris. Avec le verrouillage biométrique, les clés du coffre sont protégées par la Secure Enclave, même si vous activez iCloud.",
                "Title and site included. With the biometric lock, the vault's keys are protected by the Secure Enclave, even if you turn iCloud on.",
            ),
        ),
        (
            "faceid",
            t("Biométrie native", "Native biometrics"),
            t(
                "Face ID et Touch ID passent par LocalAuthentication\u{a0}: KeyForge ne voit jamais votre visage.",
                "Face ID and Touch ID go through LocalAuthentication: KeyForge never sees your face.",
            ),
        ),
        (
            "shield",
            t("Post-quantique", "Post-quantum"),
            t(
                "Ce que vous envoyez passe par le protocole v4 de Brocolis 🥦\u{a0}: X25519 + ML-KEM-768, et seul son destinataire l'ouvre.",
                "What you send goes through the Brocolis 🥦 v4 protocol: X25519 + ML-KEM-768, and only its recipient can open it.",
            ),
        ),
    ];
    section().class("section security").id("security").child(
        div()
            .class("wrap security__inner")
            .child(
                div()
                    .class("shield")
                    .attr("aria-hidden", "true")
                    .attr("data-reveal", "")
                    .child(div().class("shield__ring shield__ring--1"))
                    .child(div().class("shield__ring shield__ring--2"))
                    .child(div().class("shield__ring shield__ring--3"))
                    .child(div().class("shield__radar"))
                    .child(div().class("shield__core").child(icon("shield")))
                    .children(
                        ["key", "lock", "faceid", "eyeoff", "dice", "vault"]
                            .into_iter()
                            .enumerate()
                            .map(|(i, ic)| {
                                span()
                                    .class("shield__sat")
                                    .style(format!("--i:{i}"))
                                    .child(icon(ic))
                            }),
                    ),
            )
            .child(
                div()
                    .class("security__copy")
                    .child(eyebrow(t("Sécurité", "Security")))
                    .child(split(
                        h2,
                        t(
                            "Vos secrets ne quittent pas votre iPhone sans votre accord.",
                            "Your secrets don't leave your iPhone without your consent.",
                        ),
                    ))
                    .child(
                        div().class("security__points").children(
                            points
                                .into_iter()
                                .enumerate()
                                .map(|(i, (ic, title, body))| {
                                    div()
                                        .class("point")
                                        .attr("data-reveal", "")
                                        .style(format!("--d:{i}"))
                                        .child(span().class("point__icon").child(icon(ic)))
                                        .child(div().child(h3().text(title)).child(p().text(body)))
                                }),
                        ),
                    )
                    .child(button_link(
                        "btn btn--ghost",
                        ctx.href(PageKind::Security),
                        t("Lire le modèle de sécurité", "Read the security model"),
                        "arrow",
                    )),
            ),
    )
}

/// Un écran d'app miniature pour la galerie : `tab` est son onglet.
fn screen(
    l: Lang,
    tab: usize,
    title: &'static str,
    caption: &'static str,
    body: Element,
) -> Element {
    figure()
        .class("shot")
        .attr("data-reveal", "")
        .style(format!("--d:{tab}"))
        .child(
            div()
                .class("phone phone--mini")
                .child(div().class("phone__island"))
                .child(
                    div()
                        .class("phone__screen")
                        .child(div().class("app-bar").child(strong().text(title)))
                        .child(body)
                        .child(app_tabs(l, tab)),
                ),
        )
        .child(figcaption().text(caption))
}

/// Les cinq onglets de l'app, un écran chacun.
fn screens(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let l = ctx.lang();
    let checks = |items: Vec<(&'static str, &'static str)>| {
        div()
            .class("mini-checks")
            .children(items.into_iter().enumerate().map(|(i, (ic, s))| {
                span()
                    .class(if ic == "check" { "" } else { "is-due" })
                    .style(format!("--i:{i}"))
                    .child(icon(ic))
                    .child(span().text(s))
            }))
    };
    let row = |i: usize, ic: &'static str, name: &'static str, sub: &'static str, end: Element| {
        div()
            .class("mini-item")
            .style(format!("--i:{i}"))
            .child(span().class("mini-item__avatar").child(icon(ic)))
            .child(
                span()
                    .class("mini-item__text")
                    .child(strong().text(name))
                    .child(small().text(sub)),
            )
            .child(end)
    };
    let score = div()
        .class("mini-gauge")
        .child(span().class("mini-gauge__arc").html(r#"<svg viewBox="0 0 120 70" aria-hidden="true"><path class="mini-gauge__bg" d="M10 62a50 50 0 0 1 100 0" pathLength="1"/><path class="mini-gauge__fg" d="M10 62a50 50 0 0 1 100 0" pathLength="1"/></svg>"#))
        .child(strong().class("mini-gauge__value").text("93"))
        .child(small().class("mini-gauge__note").text(t("sur 100 · Solide", "out of 100 · Solid")))
        .child(checks(vec![
            ("bolt", t("1 mot de passe réutilisé", "1 reused password")),
            ("check", t("Sauvegarde vérifiée", "Backup verified")),
            ("refresh", t("1 clé à renouveler", "1 key to renew")),
        ]));
    let star = || span().class("mini-item__star").text("★");
    let vault = div().class("mini-list").children([
        row(
            0,
            "key",
            "GitHub",
            t("Identifiant · code", "Login · code"),
            star(),
        ),
        row(
            1,
            "card",
            t("Carte bleue", "Bank card"),
            "•••• 4821",
            star(),
        ),
        row(2, "fingerprint", t("Messagerie", "Mail"), "Passkey", span()),
        row(3, "file", t("Passeport", "Passport"), "Document", span()),
        row(4, "hash", "STRIPE_KEY", t("Clé d'API", "API key"), span()),
    ]);
    let phrase = div().class("mini-list").child(app_modes(l, 1)).child(
        div()
            .class("mini-phrase")
            .child(
                p().class("app-secret app-secret--phrase")
                    .attr("data-scramble", "passphrase")
                    .attr("data-length", "6")
                    .text(sample(Mode::Passphrase, 6, 11)),
            )
            .child(
                div()
                    .class("app-meter")
                    .attr("data-rank", "4")
                    .children((0..5).map(|i| span().style(format!("--i:{i}")))),
            )
            .child(
                p().class("app-level")
                    .child(strong().text(t("Forte", "Strong")))
                    .child(span().text(" · 63 bits")),
            ),
    );
    let chevron = || span().class("mini-item__go").text("›");
    let tools = div().class("mini-list").children([
        row(
            0,
            "badge",
            t("Identités", "Identities"),
            t("SSH, signature", "SSH, signing"),
            chevron(),
        ),
        row(
            1,
            "people",
            t("Partage", "Sharing"),
            t("Contacts, messages", "Contacts, messages"),
            chevron(),
        ),
        row(
            2,
            "braces",
            t("Développeur", "Developer"),
            t("Projets, .env", "Projects, .env"),
            chevron(),
        ),
        row(
            3,
            "lifebuoy",
            t("Récupération", "Recovery"),
            t("Sauvegardes", "Backups"),
            chevron(),
        ),
        row(
            4,
            "list",
            t("Journal", "Log"),
            t("Sur cet appareil", "On this device"),
            chevron(),
        ),
    ]);
    let switch = || span().class("app-switch is-on");
    let settings = div().class("mini-list mini-settings").children([
        row(
            0,
            "eyeoff",
            t("Confidentialité", "Privacy"),
            t("Niveau Standard", "Standard level"),
            chevron(),
        ),
        row(
            1,
            "shield",
            "Protections",
            t("Clés, algorithmes", "Keys, algorithms"),
            chevron(),
        ),
        row(
            2,
            "cloud",
            "iCloud",
            t("Synchronisation coupée", "Sync off"),
            chevron(),
        ),
        row(
            3,
            "sun",
            t("Apparence", "Appearance"),
            t("Système", "System"),
            chevron(),
        ),
        row(
            4,
            "phone",
            t("Retours haptiques", "Haptics"),
            t("Activés", "On"),
            switch(),
        ),
    ]);
    section()
        .class("section")
        .id("screens")
        .child(div().class("wrap").child(section_head(
            t("Aperçu", "Preview"),
            t("Cinq onglets, tout à portée de main.", "Five tabs, everything within reach."),
            t(
                "En clair ou en sombre, avec des onglets sur iPhone et une barre latérale sur iPad. Illustrations\u{a0}: les données sont inventées.",
                "In light or dark, with tabs on iPhone and a sidebar on iPad. Illustrations: the data is made up, and the app itself is in French.",
            ),
        )))
        .child(
            div()
                .class("shots")
                .attr("data-drag", "")
                .attr("data-cursor", t("Glisser", "Drag"))
                .child(screen(l, 0, t("Accueil", "Home"), t("La première chose à corriger", "The first thing to fix"), score))
                .child(screen(l, 1, t("Coffre", "Vault"), t("Bien plus que des mots de passe", "Much more than passwords"), vault))
                .child(screen(l, 2, t("Générateur", "Generator"), t("Neuf sortes de secrets", "Nine kinds of secrets"), phrase))
                .child(screen(l, 3, t("Outils", "Tools"), t("Clés, partage, sauvegardes", "Keys, sharing, backups"), tools))
                .child(screen(l, 4, t("Réglages", "Settings"), t("Trois niveaux de confidentialité", "Three privacy levels"), settings)),
        )
}

fn compare(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    let rows = [
        (
            t(
                "Le même mot de passe partout",
                "The same password everywhere",
            ),
            t("Un secret unique par compte", "A unique secret per account"),
        ),
        (
            t(
                "«\u{a0}Soleil2024!\u{a0}», deviné en secondes",
                "“Summer2024!”, guessed in seconds",
            ),
            t("128 bits, hors de portée", "128 bits, out of reach"),
        ),
        (
            t(
                "Un carnet ou une note en clair",
                "A notebook or a plain note",
            ),
            t(
                "Un coffre chiffré derrière Face ID",
                "An encrypted vault behind Face ID",
            ),
        ),
        (
            t(
                "Un mot de passe copié qui traîne",
                "A copied password lying around",
            ),
            t(
                "Un presse-papiers qui s'efface seul",
                "A clipboard that clears itself",
            ),
        ),
        (
            t(
                "Un chiffrement qu'un ordinateur quantique cassera",
                "Encryption a quantum computer will break",
            ),
            t("Hybride X25519 + ML-KEM-768", "Hybrid X25519 + ML-KEM-768"),
        ),
        (
            t("Un compte de plus à créer", "Yet another account to create"),
            t("Aucune inscription, aucun serveur", "No sign-up, no server"),
        ),
    ];
    section()
        .class("section wrap")
        .id("compare")
        .child(section_head(
            t("Avant, après", "Before, after"),
            t("Finies les mauvaises habitudes.", "Goodbye, bad habits."),
            t(
                "Ce que KeyForge change au quotidien.",
                "What KeyForge changes every day.",
            ),
        ))
        .child(
            div()
                .class("compare")
                .child(
                    div()
                        .class("compare__head")
                        .child(span().text(t("Sans KeyForge", "Without KeyForge")))
                        .child(
                            span()
                                .class("grad")
                                .text(t("Avec KeyForge", "With KeyForge")),
                        ),
                )
                .children(rows.into_iter().enumerate().map(|(i, (before, after))| {
                    div()
                        .class("compare__row")
                        .attr("data-reveal", "")
                        .style(format!("--d:{i}"))
                        .child(
                            p().class("compare__before")
                                .child(icon("x"))
                                .child(span().text(before)),
                        )
                        .child(span().class("compare__arrow").child(icon("arrow")))
                        .child(
                            p().class("compare__after")
                                .child(icon("check"))
                                .child(span().text(after)),
                        )
                })),
        )
}

/// Les questions fréquentes, partagées avec le centre d'aide.
pub fn faq_items(lang: Lang) -> Vec<(&'static str, &'static str)> {
    let t = |fr, en| lang.t(fr, en);
    vec![
        (
            t("KeyForge est-il gratuit\u{202f}?", "Is KeyForge free?"),
            t(
                "Le prix sera annoncé à la sortie sur l'App Store. Dans tous les cas, l'app ne contient ni publicité, ni traqueur, ni compte à créer.",
                "The price will be announced at launch on the App Store. Either way, the app has no ads, no trackers and no account to create.",
            ),
        ),
        (
            t(
                "Mes mots de passe sont-ils envoyés quelque part\u{202f}?",
                "Are my passwords sent anywhere?",
            ),
            t(
                "Pas sans votre accord. L'app ne fait aucune requête réseau et, par défaut, le coffre reste sur votre appareil. Si vous activez la synchronisation dans les réglages, iOS transporte vos entrées vers vos autres appareils par votre trousseau iCloud, chiffré de bout en bout par Apple. Chaque élément y est scellé par KeyForge, sous une clé réservée à cet usage\u{202f}; celles du coffre restent sur l'appareil. Il n'existe ni compte ni serveur KeyForge.",
                "Not without your consent. The app makes no network request and, by default, the vault stays on your device. If you turn sync on in the settings, iOS carries your entries to your other devices through your iCloud Keychain, end-to-end encrypted by Apple. Each item is sealed there by KeyForge, under a key reserved for that purpose; the vault's own keys stay on the device. There is no KeyForge account or server.",
            ),
        ),
        (
            t(
                "Que se passe-t-il si je perds mon iPhone\u{202f}?",
                "What happens if I lose my iPhone?",
            ),
            t(
                "Le coffre reste chiffré. Avec le verrouillage biométrique, activé par défaut, il ne s'ouvre qu'avec votre visage, votre doigt ou le code de l'appareil\u{a0}: qui connaît ce code peut l'ouvrir. Une sauvegarde complète, chiffrée et gardée ailleurs, vous rend le coffre sur un autre iPhone. La synchronisation iCloud, coupée par défaut, y ramène vos entrées, mais ni vos documents, ni vos identités. Sans l'une ni l'autre, le coffre est perdu avec l'appareil.",
                "The vault stays encrypted. With the biometric lock, on by default, it only opens with your face, your finger or the device passcode: whoever knows that passcode can open it. A complete, encrypted backup, kept elsewhere, brings the vault back on another iPhone. iCloud sync, off by default, brings your entries back, but neither your documents nor your identities. Without either, the vault is lost with the device.",
            ),
        ),
        (
            t("Qu'est-ce que l'entropie\u{202f}?", "What is entropy?"),
            t(
                "C'est la mesure, en bits, du nombre d'essais qu'il faudrait pour deviner un secret\u{a0}: chaque bit double le travail. Au-delà de 60 bits un secret est fort, au-delà de 128 l'essayer en entier est hors de portée.",
                "It measures, in bits, how many guesses it would take to find a secret: every bit doubles the work. Above 60 bits a secret is strong, above 128 trying them all is out of reach.",
            ),
        ),
        (
            t(
                "Mot de passe ou phrase de passe\u{202f}?",
                "Password or passphrase?",
            ),
            t(
                "Un mot de passe aléatoire est le plus compact\u{202f}; une phrase de passe est bien plus facile à retenir et à taper. Six mots de la liste valent 60 bits\u{a0}: parfait pour un mot de passe que vous devez taper de mémoire.",
                "A random password is the most compact; a passphrase is much easier to remember and type. Six words from the list are worth 60 bits: perfect for a password you must type from memory.",
            ),
        ),
        (
            t(
                "Quels appareils sont pris en charge\u{202f}?",
                "Which devices are supported?",
            ),
            t(
                "Les iPhone et iPad sous iOS 17 ou plus récent. Quelques fonctions demandent davantage\u{a0}: les codes de validation au-dessus du clavier, iOS 18\u{202f}; le transfert vers Mots de passe, iOS 26\u{202f}; l'enregistrement depuis Safari, iOS 26.2. Ce site, lui, s'installe comme une app web et fonctionne hors ligne.",
                "iPhone and iPad running iOS 17 or later. A few features need more: verification codes above the keyboard, iOS 18; transfer to the Passwords app, iOS 26; saving from Safari, iOS 26.2. The app's interface is in French. This website, for its part, installs as a web app and works offline.",
            ),
        ),
        (
            t(
                "Que devient mon coffre de KeyForge 1\u{202f}?",
                "What happens to my KeyForge 1 vault?",
            ),
            t(
                "À la première ouverture, KeyForge 2 le reprend sous une seule authentification, relit chaque entrée et rend compte. L'ancien coffre reste en place tant que le nouveau n'a pas été vérifié, puis rouvert à un autre lancement. Vos anciennes sauvegardes se restaurent toujours.",
                "On first launch, KeyForge 2 carries it over with a single authentication, reads every entry back and reports. The old vault stays in place until the new one has been verified, then reopened on a later launch. Your older backups can still be restored.",
            ),
        ),
        (
            t(
                "Le générateur de ce site est-il sûr\u{202f}?",
                "Is this website's generator safe?",
            ),
            t(
                "Il tourne entièrement dans votre navigateur, en WebAssembly, avec crypto.getRandomValues. Aucune valeur n'est envoyée au serveur\u{a0}: vous pouvez même couper le réseau avant de l'utiliser.",
                "It runs entirely in your browser, in WebAssembly, with crypto.getRandomValues. No value is sent to the server: you can even go offline before using it.",
            ),
        ),
        (
            t(
                "Que veut dire «\u{a0}post-quantique\u{a0}»\u{202f}?",
                "What does “post-quantum” mean?",
            ),
            t(
                "Un ordinateur quantique assez puissant casserait X25519 et les autres échanges de clés classiques, et des messages enregistrés aujourd'hui pourraient alors être déchiffrés. ML-KEM-768 (FIPS 203) résiste à ces attaques. KeyForge combine les deux, comme Brocolis 🥦\u{a0}: il faudrait casser X25519 et ML-KEM-768 à la fois. Les parties symétriques (AES-256, Argon2id) gardent 128 bits de sécurité face à un ordinateur quantique.",
                "A powerful enough quantum computer would break X25519 and other classic key exchanges, and messages recorded today could then be decrypted. ML-KEM-768 (FIPS 203) resists those attacks. KeyForge combines both, like Brocolis 🥦: an attacker would have to break X25519 and ML-KEM-768 at once. The symmetric parts (AES-256, Argon2id) keep 128 bits of security against a quantum computer.",
            ),
        ),
        (
            t("Qu'est-ce que Brocolis 🥦\u{202f}?", "What is Brocolis 🥦?"),
            t(
                "Le projet de chiffrement post-quantique auquel KeyForge confie ses partages\u{a0}: protocole v4 (X25519 + ML-KEM-768, triple cliquet, en-têtes chiffrés), clés protégées par Argon2id, avec une implémentation de référence en Rust et des vecteurs de test. Le site et l'app se servent tous deux de sa crate\u{a0}: les textes qu'ils chiffrent s'ouvrent aussi dans les apps Brocolis.",
                "The post-quantum encryption project KeyForge hands its sharing to: the v4 protocol (X25519 + ML-KEM-768, triple ratchet, encrypted headers), Argon2id-protected keys, with a reference implementation in Rust and test vectors. The website and the app both use its crate: the texts they encrypt also open in the Brocolis apps.",
            ),
        ),
        (
            t("Le code est-il public\u{202f}?", "Is the code public?"),
            t(
                "Le site et l'application sont développés dans le dépôt GitHub du projet\u{a0}: vous pouvez y lire le code, suivre les versions et signaler un problème. Aucun auditeur indépendant ne l'a encore examiné.",
                "The website and the app are developed in the project's GitHub repository: read the code, follow releases and report issues there. No independent auditor has examined it yet.",
            ),
        ),
    ]
}

pub fn faq_list(lang: Lang) -> Element {
    div()
        .class("faq")
        .children(faq_items(lang).into_iter().enumerate().map(|(i, (q, a))| {
            details()
                .class("faq__item")
                .attr("data-reveal", "")
                .style(format!("--d:{}", i % 4))
                .child(
                    summary()
                        .child(span().class("faq__q").text(q))
                        .child(span().class("faq__plus").attr("aria-hidden", "true")),
                )
                .child(div().class("faq__a").child(div().child(p().text(a))))
        }))
}

fn faq(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    section()
        .class("section wrap")
        .id("faq")
        .child(section_head(
            "FAQ",
            t("Vos questions, nos réponses.", "Your questions, answered."),
            t(
                "Et si la vôtre n'y est pas, le centre d'aide va plus loin.",
                "And if yours is missing, the help center goes further.",
            ),
        ))
        .child(faq_list(ctx.lang()))
        .child(
            div()
                .class("center")
                .attr("data-reveal", "")
                .child(button_link(
                    "btn btn--ghost",
                    ctx.href(PageKind::Help),
                    t("Ouvrir le centre d'aide", "Open the help center"),
                    "lifebuoy",
                )),
        )
}

fn download(ctx: &Ctx) -> Element {
    let t = |fr, en| ctx.t(fr, en);
    section()
        .class("download")
        .id("download")
        .child(div().class("download__bg").attr("aria-hidden", "true").child(canvas().class("embers").attr("data-count", "50")))
        .child(
            div()
                .class("wrap download__inner")
                .child(div().class("download__logo").attr("data-reveal", "").child(logo("download")))
                .child(split(h2, t("Prêt à forger vos clés\u{202f}?", "Ready to forge your keys?")))
                .child(p().class("lead").attr("data-reveal", "").text(t(
                    "KeyForge arrive sur l'App Store pour iPhone et iPad (iOS 17 ou plus récent). En attendant, installez ce site\u{a0}: il fonctionne hors ligne, avec le générateur et le testeur.",
                    "KeyForge is coming to the App Store for iPhone and iPad (iOS 17 or later). Meanwhile, install this website: it works offline, with the generator and the tester.",
                )))
                .child(
                    div()
                        .class("download__actions")
                        .attr("data-reveal", "")
                        .child(
                            a().class("store store--lg")
                                .href(format!("{REPO}/releases"))
                                .attr("data-magnetic", "")
                                .child(icon("apple"))
                                .child(span().child(small().text(t("Bientôt sur", "Coming soon to the"))).child(strong().text("App Store"))),
                        )
                        .child(button_link("btn btn--ghost btn--lg", REPO.into(), t("Voir le code source", "View the source"), "github")),
                )
                .child(p().class("download__note muted").attr("data-reveal", "").text(t(
                    "Pour être prévenu de la sortie\u{a0}: abonnez-vous au flux RSS des versions, en bas de page.",
                    "To hear about the launch: subscribe to the releases RSS feed, at the bottom of the page.",
                ))),
        )
}

fn home(ctx: &Ctx) -> Page {
    let content = html::main()
        .class("home")
        .child(hero(ctx))
        .child(marquee(ctx))
        .child(stats(ctx))
        .child(features(ctx))
        .child(steps(ctx))
        .child(generator_section(ctx))
        .child(analyzer_section(ctx))
        .child(quantum_section(ctx))
        .child(brocolis_section(ctx))
        .child(security(ctx))
        .child(screens(ctx))
        .child(compare(ctx))
        .child(faq(ctx))
        .child(download(ctx));
    layout(
        ctx,
        ctx.t("KeyForge · Forgez des clés incassables", "KeyForge · Forge unbreakable keys"),
        ctx.t(
            "KeyForge, l'app iPhone et iPad qui forge vos mots de passe et garde passkeys, codes, documents et clés dans un coffre chiffré, derrière Face ID. Sans compte ni serveur.",
            "KeyForge, the iPhone and iPad app that forges your passwords and keeps passkeys, codes, documents and keys in an encrypted vault, behind Face ID. No account, no server.",
        ),
        content,
    )
}

/// La page d'une route.
pub fn render(ctx: &Ctx) -> Page {
    match ctx.route.page {
        PageKind::Home => home(ctx),
        _ => super::docs::render(ctx),
    }
}
