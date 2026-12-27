//! Les pages de contenu : sécurité, guide, aide, nouveautés, feuille de route, presse,
//! pages légales et « introuvable ». Chacune a un en-tête animé, un sommaire qui suit la
//! lecture et des sections qui apparaissent au défilement.

use paquets::prelude::*;

use super::pages::{Ctx, REPO, eyebrow, faq_list, layout, split};
use super::roadmap::{Entry, ROADMAP, STEPS, State, Text};
use crate::i18n::Lang;
use crate::icons::{icon, logo};
use crate::routes::{PageKind, Route};

/// Un bloc de contenu.
enum Block {
    P(&'static str),
    List(Vec<&'static str>),
    Note(&'static str, &'static str),
    View(Element),
}

struct Section {
    id: &'static str,
    title: &'static str,
    blocks: Vec<Block>,
}

fn sec(id: &'static str, title: &'static str, blocks: Vec<Block>) -> Section {
    Section { id, title, blocks }
}

struct Doc {
    icon: &'static str,
    kicker: &'static str,
    title: &'static str,
    lead: &'static str,
    description: &'static str,
    sections: Vec<Section>,
}

const UPDATED_FR: &str = "Mis à jour le 24 décembre 2026";
const UPDATED_EN: &str = "Updated on December 24, 2026";

fn block(b: Block) -> Node {
    match b {
        Block::P(text) => p().text(text).into(),
        Block::List(items) => ul()
            .class("doc__list")
            .children(items.into_iter().enumerate().map(|(i, s)| {
                li().style(format!("--i:{i}"))
                    .child(icon("check"))
                    .child(span().text(s))
            }))
            .into(),
        Block::Note(ic, text) => div()
            .class("note")
            .child(span().class("note__icon").child(icon(ic)))
            .child(p().text(text))
            .into(),
        Block::View(el) => el.into(),
    }
}

fn related(ctx: &Ctx, current: PageKind) -> Element {
    let pages = [
        (PageKind::Security, "shield"),
        (PageKind::Guide, "book"),
        (PageKind::Help, "lifebuoy"),
        (PageKind::Changelog, "bolt"),
        (PageKind::Roadmap, "route"),
        (PageKind::Press, "news"),
        (PageKind::Privacy, "eyeoff"),
    ];
    section()
        .class("related wrap")
        .child(
            h2().class("related__title")
                .attr("data-reveal", "")
                .text(ctx.t("À lire aussi", "Read next")),
        )
        .child(
            div().class("related__grid").children(
                pages
                    .into_iter()
                    .filter(|(p, _)| *p != current)
                    .take(4)
                    .enumerate()
                    .map(|(i, (page, ic))| {
                        a().class("related__card")
                            .href(ctx.href(page))
                            .attr("data-reveal", "")
                            .attr("data-spot", "")
                            .style(format!("--d:{i}"))
                            .child(span().class("feature__icon").child(icon(ic)))
                            .child(strong().text(page.label(ctx.lang())))
                            .child(span().class("related__arrow").child(icon("arrow")))
                    }),
            ),
        )
}

fn doc_page(ctx: &Ctx, doc: Doc) -> Page {
    let lang = ctx.lang();
    let toc = nav()
        .class("toc")
        .attr("aria-label", ctx.t("Sur cette page", "On this page"))
        .child(
            p().class("toc__title")
                .text(ctx.t("Sur cette page", "On this page")),
        )
        .child(ol().children(doc.sections.iter().enumerate().map(|(i, s)| {
            li().child(
                a().href(format!("#{}", s.id))
                    .child(span().class("toc__n").text(format!("{:02}", i + 1)))
                    .child(span().text(s.title)),
            )
        })));
    let article = article()
        .class("doc")
        .children(doc.sections.into_iter().enumerate().map(|(i, s)| {
            section()
                .id(s.id)
                .class("doc__section")
                .attr("data-reveal", "")
                .child(
                    h2().child(span().class("doc__n").text(format!("{:02}", i + 1)))
                        .child(span().text(s.title)),
                )
                .children(s.blocks.into_iter().map(block))
        }));
    let content = html::main()
        .class("page")
        .child(
            header()
                .class("page-hero")
                .child(
                    div()
                        .class("page-hero__bg")
                        .attr("aria-hidden", "true")
                        .child(div().class("blob blob--a"))
                        .child(div().class("blob blob--b"))
                        .child(div().class("hero__grid")),
                )
                .child(
                    div()
                        .class("wrap page-hero__inner")
                        .child(
                            nav()
                                .class("crumbs")
                                .attr("aria-label", ctx.t("Fil d'Ariane", "Breadcrumb"))
                                .attr("data-reveal", "")
                                .child(
                                    a().href(ctx.href(PageKind::Home))
                                        .text(ctx.t("Accueil", "Home")),
                                )
                                .child(span().text("/"))
                                .child(
                                    span()
                                        .attr("aria-current", "page")
                                        .text(ctx.route.page.label(lang)),
                                ),
                        )
                        .child(
                            span()
                                .class("page-hero__icon")
                                .attr("data-reveal", "")
                                .child(icon(doc.icon)),
                        )
                        .child(eyebrow(doc.kicker))
                        .child(split(h1, doc.title))
                        .child(
                            p().class("lead")
                                .attr("data-reveal", "")
                                .style("--d:2")
                                .text(doc.lead),
                        )
                        .child(
                            p().class("page-hero__meta")
                                .attr("data-reveal", "")
                                .style("--d:3")
                                .child(icon("bolt"))
                                .child(span().text(lang.t(UPDATED_FR, UPDATED_EN))),
                        ),
                ),
        )
        .child(
            div()
                .class("wrap doc-layout")
                .child(aside().class("doc-side").child(toc))
                .child(article),
        )
        .child(related(ctx, ctx.route.page));
    layout(
        ctx,
        &format!("{} · KeyForge", ctx.route.page.label(lang)),
        doc.description,
        content,
    )
}

// ----- Contenus --------------------------------------------------------------------------

fn security(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    Doc {
        icon: "shield",
        kicker: t("Modèle de sécurité", "Security model"),
        title: t("Ce qui protège vos secrets.", "What protects your secrets."),
        lead: t(
            "KeyForge repose sur un principe simple\u{a0}: tout se passe sur votre appareil, et rien n'en sort sans votre accord. Voici comment KeyForge\u{a0}2 génère, range et protège vos secrets, et ce qu'il ne peut pas promettre.",
            "KeyForge rests on a simple principle: everything happens on your device, and nothing leaves it without your consent. Here is how KeyForge 2 generates, stores and protects your secrets, and what it cannot promise.",
        ),
        description: t(
            "Le modèle de sécurité de KeyForge\u{a0}: coffre chiffré entrée par entrée, Secure Enclave, sauvegardes vérifiables, partage post-quantique, iCloud en option, et ses limites.",
            "KeyForge's security model: a vault encrypted entry by entry, Secure Enclave, verifiable backups, post-quantum sharing, optional iCloud, and its limits.",
        ),
        sections: vec![
            sec(
                "principles",
                t("Les principes", "Principles"),
                vec![Block::List(vec![
                    t(
                        "Aucun serveur\u{a0}: rien à pirater de notre côté, aucune base de données de vos secrets.",
                        "No server: nothing to breach on our side, no database of your secrets.",
                    ),
                    t(
                        "Aucun compte\u{a0}: pas d'adresse e-mail, pas de mot de passe maître à oublier ou à voler.",
                        "No account: no e-mail address, no master password to forget or steal.",
                    ),
                    t(
                        "Aucun algorithme maison\u{a0}: Brocolis 🥦, RustCrypto et Apple fournissent la cryptographie, KeyForge les assemble.",
                        "No home-made algorithm: Brocolis 🥦, RustCrypto and Apple provide the cryptography, KeyForge puts them together.",
                    ),
                    t(
                        "Aucun client réseau dans l'app\u{a0}: un contrôle automatique le vérifie à chaque changement du code.",
                        "No network client in the app: an automatic check verifies it at every change to the code.",
                    ),
                ])],
            ),
            sec(
                "generation",
                t("La génération", "Generation"),
                vec![
                    Block::P(t(
                        "Chaque caractère, mot ou chiffre est tiré par le générateur cryptographique d'iOS, par un tirage uniforme\u{a0}: le calcul n'en favorise aucun.",
                        "Every character, word or digit is drawn by iOS's cryptographic generator, uniformly: the computation favours none.",
                    )),
                    Block::P(t(
                        "Quand plusieurs familles de caractères sont choisies, l'app en place au moins une de chaque, puis mélange le tout pour que leur position ne révèle rien.",
                        "When several character classes are chosen, the app places at least one of each, then shuffles everything so their position reveals nothing.",
                    )),
                    Block::Note(
                        "dice",
                        t(
                            "L'entropie affichée est celle de la méthode de génération, pas une estimation\u{a0}: 20 caractères parmi 86 symboles valent 128 bits.",
                            "The entropy shown is that of the generation method, not a guess: 20 characters out of 86 symbols are worth 128 bits.",
                        ),
                    ),
                ],
            ),
            sec(
                "storage",
                t("Le coffre", "The vault"),
                vec![
                    Block::P(t(
                        "Chaque entrée est chiffrée à part en XChaCha20-Poly1305, titre et site compris, dans une base que l'app garde sur l'appareil. Si une entrée a été retirée, échangée ou remise à une ancienne version hors de l'app, KeyForge le voit et le dit, sans rien effacer.",
                        "Every entry is encrypted on its own with XChaCha20-Poly1305, title and site included, in a database the app keeps on the device. If an entry has been removed, swapped or put back to an older version outside the app, KeyForge notices and says so, without erasing anything.",
                    )),
                    Block::List(vec![
                        t(
                            "Chaque coffre a sa propre clé, et chaque fichier joint la sienne.",
                            "Each vault has its own key, and so does each attached file.",
                        ),
                        t(
                            "Une entrée supprimée reste trente jours dans la corbeille\u{202f}; l'historique garde les vingt dernières versions.",
                            "A deleted entry stays thirty days in the trash; the history keeps the last twenty versions.",
                        ),
                        t(
                            "La base ne part pas dans les sauvegardes d'iOS, et supprimer l'app la supprime.",
                            "The database does not go into iOS backups, and deleting the app deletes it.",
                        ),
                    ]),
                ],
            ),
            sec(
                "keys",
                t("Les clés", "The keys"),
                vec![
                    Block::P(t(
                        "Trois clés de 256 bits, tirées sur l'appareil, restent dans son trousseau\u{a0}: une pour le coffre, une pour les identités, une pour le remplissage automatique. Avec le verrouillage biométrique (activé par défaut), elles sont enveloppées par une clé née dans la Secure Enclave, la puce de sécurité d'Apple, qui ne s'en sert qu'après Face ID, Touch ID ou le code.",
                        "Three 256-bit keys, drawn on the device, stay in its keychain: one for the vault, one for identities, one for AutoFill. With the biometric lock (on by default), they are wrapped by a key born in the Secure Enclave, Apple's security chip, which only uses it after Face ID, Touch ID or the passcode.",
                    )),
                    Block::P(t(
                        "Verrouillage coupé, ou appareil sans code\u{a0}: elles restent dans le trousseau de l'appareil, sans cette enveloppe, et le coffre s'ouvre sans rien demander. L'écran «\u{a0}Réglages → Protections\u{a0}» dit où sont les clés\u{202f}; vous pouvez y faire relire tout le coffre et renouveler les clés.",
                        "With the lock off, or on a device without a passcode, they stay in the device's keychain, without that wrapping, and the vault opens without asking for anything. The “Réglages → Protections” screen says where the keys are; from there, you can have the whole vault read back and renew the keys.",
                    )),
                ],
            ),
            sec(
                "unlock",
                t("Le verrouillage", "Locking"),
                vec![
                    Block::P(t(
                        "Face ID, Touch ID ou le code ouvrent le coffre par le framework LocalAuthentication d'Apple\u{a0}: KeyForge ne voit jamais votre visage ni votre empreinte. Trois niveaux règlent la suite, et chaque réglage se change à part.",
                        "Face ID, Touch ID or the passcode opens the vault through Apple's LocalAuthentication framework: KeyForge never sees your face or fingerprint. Three levels set what follows, and each setting can be changed on its own.",
                    )),
                    Block::List(vec![
                        t(
                            "Standard, par défaut\u{a0}: le coffre se referme après deux minutes sans activité, une minute en arrière-plan, quatre heures dans tous les cas. Exporter, partager ou effacer pour de bon redemande votre accord, sauf si vous venez de le donner.",
                            "Standard, the default: the vault closes after two minutes without activity, one minute in the background, four hours in any case. Exporting, sharing or erasing for good asks for your consent again, unless you have just given it.",
                        ),
                        t(
                            "Renforcé\u{a0}: révéler ou copier un secret le redemande aussi, et le coffre se referme dès que vous quittez l'app.",
                            "Renforcé (reinforced): revealing or copying a secret asks too, and the vault closes as soon as you leave the app.",
                        ),
                        t(
                            "Maximal\u{a0}: les délais les plus courts, et chaque geste sensible se confirme, à chaque fois.",
                            "Maximal: the shortest delays, and every sensitive action is confirmed, every time.",
                        ),
                        t(
                            "Dans le sélecteur d'apps, et pendant un enregistrement ou une recopie d'écran, un cache opaque couvre toute l'app, sauf si vous coupez ces réglages.",
                            "In the app switcher, and while the screen is recorded or mirrored, an opaque cover hides the whole app, unless you turn those settings off.",
                        ),
                    ]),
                ],
            ),
            sec(
                "autofill",
                t("Le remplissage automatique", "AutoFill"),
                vec![
                    Block::P(t(
                        "L'extension qui remplit vos mots de passe ne voit pas le coffre. Elle reçoit une copie scellée de ce qui sert à se connecter (titres, sites, identifiants, mots de passe, codes, passkeys), sous une clé qui n'ouvre rien d'autre.",
                        "The extension that fills in your passwords does not see the vault. It receives a sealed copy of what signing in requires (titles, sites, usernames, passwords, codes, passkeys), under a key that opens nothing else.",
                    )),
                    Block::List(vec![
                        t(
                            "Rien n'est rempli sans Face ID, Touch ID ou le code, même si le verrouillage de l'app est coupé. Seul un appareil sans code n'a rien à demander.",
                            "Nothing is filled in without Face ID, Touch ID or the passcode, even if the app's lock is off. Only a device without a passcode has nothing to ask for.",
                        ),
                        t(
                            "Un mot de passe est proposé à son site\u{202f}; pour le donner ailleurs, KeyForge vous avertit et demande confirmation.",
                            "A password is offered to its own site; to give it elsewhere, KeyForge warns you and asks for confirmation.",
                        ),
                        t(
                            "Une passkey ne sert que sur le site pour lequel elle a été créée.",
                            "A passkey only works on the site it was created for.",
                        ),
                    ]),
                ],
            ),
            sec(
                "clipboard",
                t("Le presse-papiers", "The clipboard"),
                vec![Block::P(t(
                    "Un secret copié s'efface tout seul, après 30 secondes par défaut (de 10 secondes à 5 minutes, au choix). Sauf si vous changez ce réglage, il reste sur cet appareil\u{a0}: le presse-papiers universel ne l'envoie pas aux autres.",
                    "A copied secret clears itself, after 30 seconds by default (from 10 seconds to 5 minutes, your choice). Unless you change this setting, it stays on this device: Universal Clipboard doesn't send it to the others.",
                ))],
            ),
            sec(
                "backups",
                t("Les sauvegardes", "Backups"),
                vec![
                    Block::P(t(
                        "Une sauvegarde est un fichier .keyforge, que vous gardez où vous voulez. Une clé aléatoire le chiffre en XChaCha20-Poly1305\u{202f}; votre phrase protège cette clé par Argon2id (64 Mio, 3 passes). Sans la phrase, ni les noms ni le contenu ne se lisent, et personne ne peut la retrouver. Le nom proposé pour le fichier porte seulement la date du jour.",
                        "A backup is a .keyforge file, which you keep wherever you like. A random key encrypts it with XChaCha20-Poly1305; your passphrase protects that key through Argon2id (64 MiB, 3 passes). Without the passphrase, neither the names nor the content can be read, and nobody can recover it. The suggested file name only carries the day's date.",
                    )),
                    Block::List(vec![
                        t(
                            "KeyForge relit le fichier en entier avant de vous le rendre. Vous pouvez refaire cette vérification quand vous voulez, sans rien restaurer.",
                            "KeyForge reads the file back in full before handing it to you. You can run that check again whenever you like, without restoring anything.",
                        ),
                        t(
                            "Une restauration montre d'abord ce qu'elle changerait, puis s'écrit d'un bloc\u{a0}: tout, ou rien.",
                            "A restore first shows what it would change, then writes in one go: everything, or nothing.",
                        ),
                        t(
                            "La phrase compte au moins 8 caractères. KeyForge en propose une de six mots.",
                            "The passphrase has at least 8 characters. KeyForge offers a six-word one.",
                        ),
                    ]),
                ],
            ),
            sec(
                "icloud",
                t(
                    "La synchronisation iCloud, en option",
                    "iCloud sync, optional",
                ),
                vec![
                    Block::P(t(
                        "Coupée par défaut, elle s'active dans les réglages de KeyForge («\u{a0}Synchroniser avec iCloud\u{a0}»). Vos entrées passent alors par votre trousseau iCloud, chiffré de bout en bout par Apple, vers les appareils de votre compte où il est activé. C'est iOS qui les transporte\u{a0}: il n'existe ni compte ni serveur KeyForge.",
                        "Off by default, it is turned on in KeyForge's settings (“Synchroniser avec iCloud”, sync with iCloud). Your entries then travel through your iCloud Keychain, end-to-end encrypted by Apple, to the devices of your account that have it on. iOS carries them: there is no KeyForge account or server.",
                    )),
                    Block::List(vec![
                        t(
                            "Partent\u{a0}: les coffres, leurs entrées et la corbeille, les codes, les passkeys, les clés SSH et les certificats rangés comme entrées, les projets et quelques réglages. Restent sur l'appareil\u{a0}: documents et fichiers joints, identités et leurs clés privées, contacts, historique, journal et sauvegardes.",
                            "What leaves: vaults, their entries and the trash, codes, passkeys, SSH keys and certificates stored as entries, projects and a few settings. What stays on the device: documents and attached files, identities and their private keys, contacts, history, log and backups.",
                        ),
                        t(
                            "Chaque élément est scellé par KeyForge avant de partir, sous une clé réservée à la synchronisation. Les clés du coffre, elles, restent sur l'appareil.",
                            "Each item is sealed by KeyForge before leaving, under a key reserved for syncing. The vault's own keys stay on the device.",
                        ),
                        t(
                            "Cette clé de synchronisation est dans votre trousseau iCloud\u{a0}: qui entre dans votre compte Apple et ses appareils de confiance peut lire la copie, comme pour l'app Mots de passe.",
                            "That sync key is in your iCloud Keychain: whoever gets into your Apple Account and its trusted devices can read the copy, as with the Passwords app.",
                        ),
                        t(
                            "L'activer sur un appareil l'active pour tous ceux du compte où KeyForge est installé. Une suppression suit aussi\u{a0}: la synchronisation ne remplace pas une sauvegarde.",
                            "Turning it on from one device turns it on for every device of the account that has KeyForge. Deletions follow too: sync does not replace a backup.",
                        ),
                        t(
                            "La couper efface la copie d'iCloud pour tout le compte, et chaque appareil garde son coffre.",
                            "Turning it off erases the iCloud copy for the whole account, and every device keeps its own vault.",
                        ),
                    ]),
                ],
            ),
            sec(
                "post-quantum",
                t("Le partage post-quantique", "Post-quantum sharing"),
                vec![
                    Block::P(t(
                        "Un ordinateur quantique suffisamment puissant casserait X25519 et les échanges de clés classiques. Un attaquant patient peut déjà enregistrer des messages chiffrés aujourd'hui pour les lire ce jour-là. KeyForge chiffre donc ses partages avec le protocole v4 de Brocolis 🥦, hybride\u{a0}: il faudrait casser à la fois X25519 et ML-KEM-768.",
                        "A powerful enough quantum computer would break X25519 and classic key exchanges. A patient attacker can already record encrypted messages today to read them on that day. So KeyForge encrypts its shares with the Brocolis 🥦 v4 protocol, a hybrid: one would have to break both X25519 and ML-KEM-768.",
                    )),
                    Block::List(vec![
                        t(
                            "Votre identité a un paquet de clés publiques, signé, que vous donnez librement. Un paquet sans ML-KEM est refusé\u{a0}: pas de repli classique.",
                            "Your identity has a signed bundle of public keys, which you hand out freely. A bundle without ML-KEM is refused: no classic fallback.",
                        ),
                        t(
                            "Trois échanges X25519 et une encapsulation ML-KEM-768 (FIPS 203) sont mélangés par HKDF-SHA256 dans la clé de session. Dans une conversation, un triple cliquet la renouvelle.",
                            "Three X25519 exchanges and one ML-KEM-768 encapsulation (FIPS 203) are mixed by HKDF-SHA256 into the session key. In a conversation, a triple ratchet renews it.",
                        ),
                        t(
                            "L'identité de l'expéditeur et les en-têtes voyagent chiffrés\u{a0}: un observateur ne voit pas qui écrit.",
                            "The sender's identity and the headers travel encrypted: an observer doesn't see who writes.",
                        ),
                        t(
                            "Un message ne s'ouvre qu'une fois\u{a0}: KeyForge range aussitôt son contenu dans le coffre, et refuse un rejeu.",
                            "A message opens only once: KeyForge puts its content in the vault right away, and refuses a replay.",
                        ),
                        t(
                            "Rien ne prouve d'avance qu'un paquet vient de la bonne personne\u{a0}: comparez vos empreintes de vive voix, une fois.",
                            "Nothing proves in advance that a bundle comes from the right person: compare your fingerprints out loud, once.",
                        ),
                    ]),
                ],
            ),
            sec(
                "brocolis",
                t("Brocolis 🥦", "Brocolis 🥦"),
                vec![
                    Block::P(t(
                        "Pour ses partages, et pour protéger la clé d'une sauvegarde par votre phrase, KeyForge n'invente rien\u{a0}: l'app et ce site se servent de la même crate Rust, brocolis-proto, avec ses vecteurs de test publics.",
                        "For its shares, and to protect a backup's key with your passphrase, KeyForge invents nothing: the app and this website use the same Rust crate, brocolis-proto, with its public test vectors.",
                    )),
                    Block::List(vec![
                        t(
                            "Un message partagé s'écrit [[BROCOLIS:v4:…]]\u{a0}: AES-256-GCM, en-têtes chiffrés.",
                            "A shared message reads [[BROCOLIS:v4:…]]: AES-256-GCM, encrypted headers.",
                        ),
                        t(
                            "La clé d'une sauvegarde s'écrit [[BROCOLIS-CLE:v2:…]]\u{a0}: Argon2id, puis AES-256-GCM. Des paramètres hors bornes sont refusés avant tout calcul.",
                            "A backup's key reads [[BROCOLIS-CLE:v2:…]]: Argon2id, then AES-256-GCM. Out-of-bounds parameters are refused before any computation.",
                        ),
                        t(
                            "Les sauvegardes texte de KeyForge 1, faites de ces deux jetons, se restaurent toujours.",
                            "KeyForge 1's text backups, made of these two tokens, can still be restored.",
                        ),
                    ]),
                    Block::View(
                        a().class("btn btn--ghost")
                            .href(super::pages::BROCOLIS)
                            .attr("target", "_blank")
                            .attr("rel", "noopener")
                            .child(icon("github"))
                            .child(
                                span()
                                    .text(t("Voir brocolis sur GitHub", "See brocolis on GitHub")),
                            ),
                    ),
                ],
            ),
            sec(
                "network",
                t("Le réseau", "The network"),
                vec![Block::P(t(
                    "L'application ne contient aucun code réseau\u{a0}: aucune requête, aucune analyse d'audience, aucun rapport de plantage envoyé par l'app. Son manifeste de confidentialité déclare qu'aucune donnée n'est collectée. La synchronisation iCloud, si vous l'activez, est assurée par iOS.",
                    "The app contains no networking code: no request, no analytics, no crash report sent by the app. Its privacy manifest declares that no data is collected. iCloud sync, if you turn it on, is handled by iOS.",
                ))],
            ),
            sec(
                "website",
                t("Ce site", "This website"),
                vec![
                    Block::P(t(
                        "Le site est une application Paquets écrite en Rust. Le générateur, le testeur, l'échange post-quantique et le scelleur tournent dans votre navigateur, en WebAssembly\u{a0}: ce que vous y tapez ou générez n'est jamais envoyé.",
                        "The website is a Paquets application written in Rust. The generator, the tester, the post-quantum exchange and the sealer run in your browser, in WebAssembly: what you type or generate there is never sent.",
                    )),
                    Block::List(vec![
                        t(
                            "L'identité post-quantique de l'échange n'existe que dans l'onglet, le temps de sa session.",
                            "The exchange's post-quantum identity only exists in the tab, for its session.",
                        ),
                        t(
                            "Aucun script tiers, aucune police externe, aucun cookie.",
                            "No third-party script, no external font, no cookie.",
                        ),
                        t(
                            "Un service worker qui garde le site disponible hors ligne.",
                            "A service worker that keeps the site available offline.",
                        ),
                    ]),
                ],
            ),
            sec(
                "limits",
                t("Les limites", "Limits"),
                vec![
                    Block::List(vec![
                        t(
                            "Aucune app ne protège d'un appareil déjà compromis (jailbreak, logiciel espion), ni de quelqu'un qui connaît votre code.",
                            "No app protects against an already compromised device (jailbreak, spyware), or against someone who knows your passcode.",
                        ),
                        t(
                            "Sans synchronisation iCloud ni sauvegarde, perdre l'appareil, c'est perdre le coffre.",
                            "Without iCloud sync or a backup, losing the device means losing the vault.",
                        ),
                        t(
                            "Qui copierait les fichiers de l'app verrait combien d'éléments ils contiennent, leur taille arrondie, leur répartition entre les coffres et la taille des fichiers joints\u{a0}: ni titre, ni site, ni secret.",
                            "Someone copying the app's files would see how many items they hold, their rounded size, how they are spread across vaults and the size of attached files: no title, no site, no secret.",
                        ),
                        t(
                            "Hors ligne, KeyForge ne peut pas savoir si un site a laissé fuir votre mot de passe. Il sait le comparer à une liste que vous téléchargez vous-même.",
                            "Offline, KeyForge cannot know whether a site leaked your password. It can compare it with a list you download yourself.",
                        ),
                        t(
                            "La Secure Enclave et les signatures ne sont pas post-quantiques\u{a0}: elles protègent l'appareil aujourd'hui, pas un message intercepté.",
                            "The Secure Enclave and signatures are not post-quantum: they protect the device today, not an intercepted message.",
                        ),
                    ]),
                    Block::Note(
                        "help",
                        t(
                            "Aucun audit indépendant n'a encore eu lieu, ni sur KeyForge, ni sur Brocolis 🥦. C'est une étape prévue avant la sortie sur l'App Store.",
                            "No independent audit has taken place yet, neither on KeyForge nor on Brocolis 🥦. It is a planned step before the App Store release.",
                        ),
                    ),
                ],
            ),
            sec(
                "report",
                t("Signaler une faille", "Report a vulnerability"),
                vec![
                    Block::P(t(
                        "Vous avez trouvé un problème de sécurité\u{202f}? Merci de le signaler de façon privée via l'onglet «\u{a0}Security\u{a0}» du dépôt GitHub, plutôt que dans une issue publique.",
                        "Found a security issue? Please report it privately through the repository's GitHub “Security” tab rather than in a public issue.",
                    )),
                    Block::View(
                        a().class("btn btn--ghost")
                            .href(format!("{REPO}/security"))
                            .attr("target", "_blank")
                            .attr("rel", "noopener")
                            .child(icon("shield"))
                            .child(span().text(t("Signaler en privé", "Report privately"))),
                    ),
                ],
            ),
        ],
    }
}

fn entropy_table(l: Lang) -> Element {
    let t = |fr, en| l.t(fr, en);
    let rows = [
        (
            t("PIN de 6 chiffres", "6-digit PIN"),
            "20",
            t("Très faible", "Very weak"),
            1,
        ),
        (
            t("8 caractères, minuscules", "8 lowercase characters"),
            "38",
            t("Correcte", "Fair"),
            3,
        ),
        (
            t("Phrase de 5 mots", "5-word passphrase"),
            "50",
            t("Correcte", "Fair"),
            3,
        ),
        (
            t("Phrase de 7 mots", "7-word passphrase"),
            "70",
            t("Forte", "Strong"),
            4,
        ),
        (
            t("16 caractères, 4 classes", "16 characters, 4 classes"),
            "103",
            t("Forte", "Strong"),
            4,
        ),
        (
            t("20 caractères, 4 classes", "20 characters, 4 classes"),
            "128",
            t("Excellente", "Excellent"),
            5,
        ),
    ];
    div().class("table-wrap").child(
        table()
            .class("etable")
            .child(
                thead().child(
                    tr().child(th().text(t("Secret", "Secret")))
                        .child(th().text(t("Bits", "Bits")))
                        .child(th().text(t("Niveau", "Level"))),
                ),
            )
            .child(
                tbody().children(rows.into_iter().map(|(name, bits, level, rank)| {
                    tr().child(td().text(name))
                        .child(td().child(strong().text(bits)))
                        .child(td().child(span().class(format!("lvl lvl--{rank}")).text(level)))
                })),
            ),
    )
}

fn guide(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    Doc {
        icon: "book",
        kicker: t("Guide", "Guide"),
        title: t(
            "Les bons mots de passe, simplement.",
            "Good passwords, simply.",
        ),
        lead: t(
            "Cinq minutes pour comprendre ce qui rend un mot de passe solide, et les quelques habitudes qui vous protègent vraiment.",
            "Five minutes to understand what makes a password strong, and the few habits that really protect you.",
        ),
        description: t(
            "Le guide KeyForge des bons mots de passe\u{a0}: longueur, phrases de passe, unicité, double authentification et que faire après une fuite.",
            "The KeyForge guide to good passwords: length, passphrases, uniqueness, two-factor authentication and what to do after a leak.",
        ),
        sections: vec![
            sec(
                "why",
                t(
                    "Comment on casse un mot de passe",
                    "How passwords get cracked",
                ),
                vec![
                    Block::P(t(
                        "Les attaquants n'essaient pas au hasard\u{a0}: ils commencent par les mots de passe des fuites, les mots du dictionnaire, les prénoms, les dates et leurs variantes («\u{a0}Soleil2024!\u{a0}»). Seul un secret vraiment aléatoire les oblige à tout essayer.",
                        "Attackers don't guess at random: they start with leaked passwords, dictionary words, names, dates and their variations (“Summer2024!”). Only a truly random secret forces them to try everything.",
                    )),
                    Block::P(t(
                        "Avec du matériel dédié, une attaque hors ligne teste des dizaines de milliards de combinaisons par seconde. C'est la base des temps de cassage affichés par KeyForge (10¹¹ essais par seconde).",
                        "With dedicated hardware, an offline attack tests tens of billions of combinations per second. That is the basis of the crack times KeyForge shows (10¹¹ guesses per second).",
                    )),
                ],
            ),
            sec(
                "length",
                t("La longueur avant tout", "Length first"),
                vec![
                    Block::P(t(
                        "Chaque caractère aléatoire multiplie le travail de l'attaquant. Ajouter des caractères rapporte plus que compliquer un mot court.",
                        "Every random character multiplies the attacker's work. Adding characters pays off more than complicating a short word.",
                    )),
                    Block::View(entropy_table(l)),
                ],
            ),
            sec(
                "passphrases",
                t("Les phrases de passe", "Passphrases"),
                vec![
                    Block::P(t(
                        "Pour ce que vous devez taper de mémoire (le mot de passe de votre ordinateur, votre compte Apple), une phrase de passe de 6 ou 7 mots tirés au hasard est idéale\u{a0}: facile à retenir, longue à deviner.",
                        "For what you must type from memory (your computer password, your Apple Account), a passphrase of 6 or 7 random words is ideal: easy to remember, slow to guess.",
                    )),
                    Block::Note(
                        "words",
                        t(
                            "Le hasard est essentiel\u{a0}: une phrase que vous inventez («\u{a0}jaime-mon-chat\u{a0}») est bien plus faible que des mots tirés par la machine.",
                            "Randomness is key: a phrase you make up (“i-love-my-cat”) is much weaker than words drawn by the machine.",
                        ),
                    ),
                ],
            ),
            sec(
                "unique",
                t("Un secret par compte", "One secret per account"),
                vec![Block::P(t(
                    "Quand un site se fait voler sa base, les mots de passe récupérés sont essayés partout ailleurs. Un mot de passe unique par compte contient les dégâts\u{a0}: c'est précisément ce que le coffre rend facile.",
                    "When a site's database is stolen, the recovered passwords are tried everywhere else. One unique password per account contains the damage: exactly what the vault makes easy.",
                ))],
            ),
            sec(
                "twofactor",
                t("La double authentification", "Two-factor authentication"),
                vec![Block::P(t(
                    "Activez-la partout où c'est possible, en priorité sur votre messagerie, votre banque et votre compte Apple. Préférez une application d'authentification ou une clé de sécurité aux SMS\u{a0}: KeyForge calcule ces codes, et garde aussi vos passkeys, qui remplacent le mot de passe et ne servent que sur leur site.",
                    "Turn it on wherever you can, first on your e-mail, your bank and your Apple Account. Prefer an authenticator app or a security key over text messages: KeyForge computes those codes, and also keeps your passkeys, which replace the password and only work on their own site.",
                ))],
            ),
            sec(
                "traps",
                t("Les pièges classiques", "Classic traps"),
                vec![Block::List(vec![
                    t(
                        "Les substitutions évidentes («\u{a0}P@ssw0rd\u{a0}»)\u{a0}: les outils d'attaque les connaissent toutes.",
                        "Obvious substitutions (“P@ssw0rd”): attack tools know them all.",
                    ),
                    t(
                        "Les informations personnelles\u{a0}: prénoms, dates, ville, animal.",
                        "Personal details: names, dates, city, pet.",
                    ),
                    t(
                        "Les suites de clavier\u{a0}: «\u{a0}azerty\u{a0}», «\u{a0}123456\u{a0}», «\u{a0}qwerty\u{a0}».",
                        "Keyboard runs: “azerty”, “123456”, “qwerty”.",
                    ),
                    t(
                        "Un mot de passe «\u{a0}fort\u{a0}» réutilisé sur plusieurs sites.",
                        "A “strong” password reused on several sites.",
                    ),
                ])],
            ),
            sec(
                "leak",
                t("Après une fuite", "After a leak"),
                vec![Block::List(vec![
                    t(
                        "Changez le mot de passe du site concerné, puis de tous les comptes où vous l'aviez réutilisé.",
                        "Change the password of the affected site, then of every account where you reused it.",
                    ),
                    t(
                        "Activez la double authentification si ce n'est pas fait.",
                        "Turn on two-factor authentication if it isn't on yet.",
                    ),
                    t(
                        "Dans KeyForge, le bilan de sécurité montre les comptes qui partagent un même mot de passe.",
                        "In KeyForge, the security checkup shows the accounts that share a password.",
                    ),
                    t(
                        "Méfiez-vous des e-mails qui profitent de l'actualité de la fuite (hameçonnage).",
                        "Beware of e-mails taking advantage of the leak in the news (phishing).",
                    ),
                ])],
            ),
        ],
    }
}

fn help(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    Doc {
        icon: "lifebuoy",
        kicker: t("Assistance", "Support"),
        title: t("Comment pouvons-nous aider\u{202f}?", "How can we help?"),
        lead: t(
            "Les parcours pas à pas de KeyForge 2, les questions fréquentes, le dépannage, et comment nous écrire.",
            "KeyForge 2 step by step, common questions, troubleshooting, and how to reach us. The app is in French: buttons are quoted as you see them on screen.",
        ),
        description: t(
            "Le centre d'aide de KeyForge\u{a0}: coffre, remplissage automatique, partage, sauvegardes, passage depuis KeyForge 1, questions fréquentes et dépannage.",
            "KeyForge's help center: vault, AutoFill, sharing, backups, moving from KeyForge 1, frequently asked questions and troubleshooting.",
        ),
        sections: vec![
            sec(
                "start",
                t("Premiers pas", "Getting started"),
                vec![Block::List(vec![
                    t(
                        "À la première ouverture, choisissez «\u{a0}Commencer\u{a0}», ou «\u{a0}Restaurer une sauvegarde\u{a0}». Si votre compte iCloud a déjà un coffre, KeyForge propose «\u{a0}Reprendre depuis iCloud\u{a0}».",
                        "On first launch, choose “Commencer” (start) or “Restaurer une sauvegarde” (restore a backup). If your iCloud account already has a vault, KeyForge offers “Reprendre depuis iCloud” (resume from iCloud).",
                    ),
                    t(
                        "L'onglet «\u{a0}Générer\u{a0}» forge un secret, même coffre fermé. Choisissez un mode, réglez-le, puis «\u{a0}Copier\u{a0}», «\u{a0}Enregistrer\u{a0}» ou «\u{a0}Envoyer\u{a0}».",
                        "The “Générer” (generate) tab forges a secret, even with the vault closed. Pick a mode, adjust it, then “Copier” (copy), “Enregistrer” (save) or “Envoyer” (send).",
                    ),
                    t(
                        "Pour tester un ancien mot de passe\u{a0}: «\u{a0}Générer → Analyser un mot de passe\u{a0}».",
                        "To test an old password: “Générer → Analyser un mot de passe” (check a password).",
                    ),
                    t(
                        "Sur iPad, une barre latérale remplace les onglets, et montre directement chaque outil. Dans une fenêtre étroite, le bouton en haut de l'écran l'ouvre.",
                        "On iPad, a sidebar replaces the tabs, and shows every tool directly. In a narrow window, the button at the top of the screen opens it.",
                    ),
                ])],
            ),
            sec(
                "vault",
                t("Ranger et retrouver", "Store and find"),
                vec![Block::List(vec![
                    t(
                        "Dans «\u{a0}Coffre\u{a0}», touchez «\u{a0}+\u{a0}» et choisissez un type\u{a0}: identifiant, carte de paiement, note, code de validation, codes de secours, clé d'API, clé SSH, certificat ou document.",
                        "In “Coffre” (vault), tap “+” and choose a type: login, payment card, note, verification code, recovery codes, API key, SSH key, certificate or document.",
                    ),
                    t(
                        "Un document vient de «\u{a0}Choisir dans Fichiers\u{a0}» ou de «\u{a0}Choisir dans Photos\u{a0}». L'original reste où il est\u{a0}: effacez-le si vous ne voulez garder que la copie chiffrée.",
                        "A document comes from “Choisir dans Fichiers” (choose in Files) or “Choisir dans Photos” (choose in Photos). The original stays where it is: delete it if you only want to keep the encrypted copy.",
                    ),
                    t(
                        "Cherchez par titre, site ou étiquette. Le menu «\u{a0}…\u{a0}» du coffre ouvre «\u{a0}Codes\u{a0}», «\u{a0}Archives\u{a0}», «\u{a0}Corbeille\u{a0}» et «\u{a0}Gérer les coffres\u{a0}».",
                        "Search by title, site or tag. The vault's “…” menu opens “Codes”, “Archives”, “Corbeille” (trash) and “Gérer les coffres” (manage vaults).",
                    ),
                    t(
                        "Une entrée modifiée par erreur\u{202f}? Dans sa fiche, «\u{a0}… → Historique\u{a0}», puis «\u{a0}Revenir à cette version\u{a0}». Supprimée\u{202f}? «\u{a0}Remettre en place\u{a0}», depuis la corbeille, pendant trente jours.",
                        "Changed an entry by mistake? On its page, “… → Historique” (history), then “Revenir à cette version” (go back to this version). Deleted it? “Remettre en place” (put back), from the trash, for thirty days.",
                    ),
                ])],
            ),
            sec(
                "autofill",
                t(
                    "Remplir mots de passe et codes",
                    "Fill in passwords and codes",
                ),
                vec![Block::List(vec![
                    t(
                        "«\u{a0}Réglages → Remplissage automatique → Activer le remplissage automatique\u{a0}» ouvre la page d'iOS\u{a0}: activez-y KeyForge.",
                        "“Réglages → Remplissage automatique → Activer le remplissage automatique” (turn on AutoFill) opens the iOS page: turn KeyForge on there.",
                    ),
                    t(
                        "Dans Safari ou une app, touchez l'identifiant proposé au-dessus du clavier, puis confirmez avec Face ID, Touch ID ou le code.",
                        "In Safari or an app, tap the login offered above the keyboard, then confirm with Face ID, Touch ID or the passcode.",
                    ),
                    t(
                        "Pour un code de validation, modifiez l'entrée du compte, puis «\u{a0}Scanner le QR code du site\u{a0}». Sur iOS 18 et plus récent, le code est proposé au-dessus du clavier.",
                        "For a verification code, edit the account's entry, then “Scanner le QR code du site” (scan the site's QR code). On iOS 18 and later, the code is offered above the keyboard.",
                    ),
                    t(
                        "Quand un site propose de créer une passkey, choisissez KeyForge. Vous retrouvez les vôtres dans «\u{a0}Outils → Identités → Passkeys\u{a0}»\u{a0}: elles sont dans votre coffre, restent sur l'appareil, ou suivent la synchronisation iCloud de KeyForge si vous l'activez. Celles de l'app Mots de passe sont gérées et synchronisées par Apple\u{a0}: elles n'y figurent pas.",
                        "When a site offers to create a passkey, choose KeyForge. You will find yours in “Outils → Identités → Passkeys” (tools, identities): they live in your vault and stay on the device, or follow KeyForge's iCloud sync if you turn it on. Those of the Passwords app are managed and synced by Apple: they aren't listed there.",
                    ),
                    t(
                        "Sur iOS 26 et plus récent, «\u{a0}Transférer vers l'app Mots de passe\u{a0}», dans la même page, copie le titre, le site, le nom d'utilisateur et le mot de passe de vos identifiants vers l'app d'Apple ou un autre gestionnaire. Le reste ne part pas.",
                        "On iOS 26 and later, “Transférer vers l'app Mots de passe” (transfer to the Passwords app), on the same page, copies the title, site, username and password of your logins to Apple's app or to another manager. The rest doesn't go.",
                    ),
                ])],
            ),
            sec(
                "checkup",
                t("Faire le bilan", "Run a checkup"),
                vec![Block::List(vec![
                    t(
                        "L'onglet «\u{a0}Accueil\u{a0}» montre votre score et la première chose à corriger. «\u{a0}Voir le détail\u{a0}» explique chaque point perdu et mène à l'entrée en cause.",
                        "The “Accueil” (home) tab shows your score and the first thing to fix. “Voir le détail” (see the details) explains every lost point and leads to the entry concerned.",
                    ),
                    t(
                        "«\u{a0}Comparer à une liste\u{a0}», sur la même page, cherche vos mots de passe dans une liste de fuites que vous avez téléchargée. Rien n'est envoyé.",
                        "“Comparer à une liste” (compare with a list), on the same page, looks for your passwords in a list of leaks you have downloaded. Nothing is sent.",
                    ),
                    t(
                        "«\u{a0}Réglages → Rappeler les échéances\u{a0}», coupé par défaut\u{a0}: une notification à 9 h quand une échéance approche ou qu'une sauvegarde est à refaire, même coffre fermé. Elle ne nomme rien.",
                        "“Réglages → Rappeler les échéances” (settings, remind me of expiry dates), off by default: a notification at 9 am when an expiry date is near or a backup is due, even with the vault closed. It names nothing.",
                    ),
                ])],
            ),
            sec(
                "share",
                t("Partager un secret", "Share a secret"),
                vec![Block::List(vec![
                    t(
                        "Échangez vos paquets de clés\u{a0}: le vôtre est dans «\u{a0}Outils → Partage → Mon paquet de clés\u{a0}»\u{202f}; celui de l'autre s'ajoute avec «\u{a0}Ajouter un contact\u{a0}».",
                        "Swap key bundles: yours is in “Outils → Partage → Mon paquet de clés” (tools, sharing, my key bundle); add theirs with “Ajouter un contact” (add a contact).",
                    ),
                    t(
                        "Appelez-vous, puis «\u{a0}Comparer l'empreinte\u{a0}»\u{a0}: c'est la seule preuve que le paquet vient de la bonne personne.",
                        "Call each other, then “Comparer l'empreinte” (compare the fingerprint): it is the only proof that the bundle comes from the right person.",
                    ),
                    t(
                        "«\u{a0}Envoyer un secret\u{a0}»\u{a0}: un texte, une entrée ou un fichier, puis «\u{a0}Chiffrer en post-quantique\u{a0}». Le message part par le canal de votre choix.",
                        "“Envoyer un secret” (send a secret): a text, an entry or a file, then “Chiffrer en post-quantique” (encrypt post-quantum). The message leaves through any channel you like.",
                    ),
                    t(
                        "«\u{a0}Recevoir\u{a0}»\u{a0}: collez le message, puis «\u{a0}Ouvrir avec mon identité\u{a0}». Il ne s'ouvre qu'une fois, et reste à l'abri dans le coffre jusqu'à ce que vous le rangiez.",
                        "“Recevoir” (receive): paste the message, then “Ouvrir avec mon identité” (open with my identity). It opens only once, and stays safe in the vault until you file it.",
                    ),
                ])],
            ),
            sec(
                "tools",
                t("Clés et projets", "Keys and projects"),
                vec![Block::List(vec![
                    t(
                        "«\u{a0}Outils → Identités → Créer une identité\u{a0}»\u{a0}: une clé SSH, une clé de signature ou une identité Brocolis. Une clé SSH, un certificat, ou une clé de signature que KeyForge a exportée s'importe au même endroit.",
                        "“Outils → Identités → Créer une identité” (create an identity): an SSH key, a signing key or a Brocolis identity. An existing SSH key, a certificate, or a signing key exported by KeyForge is imported from the same place.",
                    ),
                    t(
                        "Une identité peut avoir une échéance, à changer quand vous voulez. Sa page montre son historique et, pour une identité Brocolis, les contacts à prévenir avant de la révoquer.",
                        "An identity can have an expiry date, which you can change at any time. Its page shows its history and, for a Brocolis identity, the contacts to warn before you revoke it.",
                    ),
                    t(
                        "«\u{a0}Vérifier une signature\u{a0}» dit si un texte ou un fichier vient bien de la clé qui l'a signé. Comparez une fois l'empreinte avec un contact, gardez sa clé\u{a0}: ses signatures suivantes porteront son nom.",
                        "“Vérifier une signature” (verify a signature) tells whether a text or a file really comes from the key that signed it. Compare the fingerprint with a contact once and keep their key: their next signatures will carry their name.",
                    ),
                    t(
                        "«\u{a0}Outils → Développeur → Créer un projet\u{a0}»\u{a0}: ses secrets se rangent par environnement. Ouvrez un environnement, puis «\u{a0}Importer un .env\u{a0}»\u{a0}: KeyForge montre ce qui changerait avant d'écrire.",
                        "“Outils → Développeur → Créer un projet” (create a project): its secrets are sorted by environment. Open an environment, then “Importer un .env” (import an .env): KeyForge shows what would change before writing.",
                    ),
                    t(
                        "«\u{a0}Exporter en .env\u{a0}» écrit un fichier en clair\u{a0}: ne le mettez ni dans un dépôt, ni dans une messagerie.",
                        "“Exporter en .env” (export as .env) writes an unprotected file: don't put it in a repository or a messaging app.",
                    ),
                ])],
            ),
            sec(
                "backup",
                t("Sauvegarder et restaurer", "Back up and restore"),
                vec![Block::List(vec![
                    t(
                        "«\u{a0}Outils → Récupération → Sauvegarder maintenant\u{a0}»\u{a0}: choisissez «\u{a0}Complète\u{a0}», «\u{a0}Choisie\u{a0}» ou «\u{a0}Archive\u{a0}» (avec l'historique), une phrase, puis «\u{a0}Chiffrer et sauvegarder\u{a0}». Notez la phrase\u{a0}: personne ne peut la retrouver.",
                        "“Outils → Récupération → Sauvegarder maintenant” (back up now): choose “Complète” (complete), “Choisie” (chosen) or “Archive” (with history), a passphrase, then “Chiffrer et sauvegarder” (encrypt and back up). Write the passphrase down: nobody can recover it.",
                    ),
                    t(
                        "«\u{a0}Vérifier une sauvegarde\u{a0}» relit un fichier en entier, sans rien changer au coffre. Faites-le de temps en temps.",
                        "“Vérifier une sauvegarde” (verify a backup) reads a file in full, without changing the vault. Do it from time to time.",
                    ),
                    t(
                        "«\u{a0}Restaurer\u{a0}» montre le contenu, puis propose «\u{a0}Réunir\u{a0}» (la version la plus récente gagne, l'autre va dans l'historique), «\u{a0}Copier\u{a0}» (tout s'ajoute, même en double) ou «\u{a0}Remplacer\u{a0}» (ce que la sauvegarde ne contient pas est effacé).",
                        "“Restaurer” (restore) shows the content, then offers “Réunir” (merge: the latest version wins, the other goes to the history), “Copier” (copy: everything is added, duplicates included) or “Remplacer” (replace: whatever the backup doesn't contain is erased).",
                    ),
                    t(
                        "«\u{a0}Importer\u{a0}» lit les exports de Mots de passe d'Apple, Chrome, Edge, Firefox, Bitwarden, 1Password et Dashlane, ou tout autre CSV. Supprimez ensuite ce fichier\u{a0}: il est en clair.",
                        "“Importer” (import) reads exports from Apple's Passwords app, Chrome, Edge, Firefox, Bitwarden, 1Password and Dashlane, or any other CSV. Then delete that file: it is unprotected.",
                    ),
                    t(
                        "Pour retrouver vos entrées sur vos autres appareils\u{a0}: «\u{a0}Réglages → iCloud → Synchroniser avec iCloud\u{a0}». Documents et identités n'en font pas partie.",
                        "To find your entries on your other devices: “Réglages → iCloud → Synchroniser avec iCloud” (sync with iCloud). Documents and identities are not included.",
                    ),
                ])],
            ),
            sec(
                "keyforge-1",
                t("Venir de KeyForge 1", "Coming from KeyForge 1"),
                vec![Block::List(vec![
                    t(
                        "Ouvrez l'app mise à jour\u{a0}: «\u{a0}Mettre le coffre à jour\u{a0}» dit ce qu'elle va reprendre. Une seule authentification suffit, et un compte rendu suit.",
                        "Open the updated app: “Mettre le coffre à jour” (update the vault) says what it will carry over. A single authentication is enough, and a report follows.",
                    ),
                    t(
                        "Une source illisible arrête la reprise avant toute écriture. L'ancien coffre n'est effacé que plus tard, après une nouvelle vérification.",
                        "An unreadable source stops the move before anything is written. The old vault is only erased later, after another check.",
                    ),
                    t(
                        "Une ancienne sauvegarde, fichier ou texte collé, s'ouvre dans «\u{a0}Outils → Récupération → Restaurer\u{a0}».",
                        "An older backup, as a file or pasted text, opens in “Outils → Récupération → Restaurer” (restore).",
                    ),
                    t(
                        "La synchronisation reste comme vous l'aviez réglée. Une fois tous vos appareils à jour, «\u{a0}Effacer l'ancienne copie d'iCloud\u{a0}», dans «\u{a0}Réglages → iCloud\u{a0}».",
                        "Sync stays the way you had set it. Once all your devices are up to date, “Effacer l'ancienne copie d'iCloud” (erase the old iCloud copy), in “Réglages → iCloud”.",
                    ),
                ])],
            ),
            sec(
                "faq",
                t("Questions fréquentes", "Frequently asked questions"),
                vec![Block::View(faq_list(l))],
            ),
            sec(
                "trouble",
                t("Dépannage", "Troubleshooting"),
                vec![
                    Block::Note(
                        "faceid",
                        t(
                            "Face ID ne s'affiche pas\u{a0}: vérifiez, dans les réglages d'iOS, que KeyForge a le droit de l'utiliser. Sinon, le code de l'appareil reste proposé.",
                            "Face ID doesn't show: check, in the iOS settings, that KeyForge is allowed to use it. Otherwise, the device passcode is still offered.",
                        ),
                    ),
                    Block::Note(
                        "clipboard",
                        t(
                            "Le mot de passe copié a disparu\u{a0}: c'est l'effacement automatique. Allongez-le, jusqu'à 5 minutes, dans «\u{a0}Réglages → Confidentialité → Effacement du presse-papiers\u{a0}».",
                            "The copied password vanished: that's the automatic clearing. Lengthen it, up to 5 minutes, in “Réglages → Confidentialité → Effacement du presse-papiers” (clipboard clearing).",
                        ),
                    ),
                    Block::Note(
                        "key",
                        t(
                            "Rien n'est proposé au-dessus du clavier\u{a0}: ouvrez KeyForge et déverrouillez le coffre une fois, puis vérifiez que l'entrée porte l'adresse du site et n'est pas archivée.",
                            "Nothing is offered above the keyboard: open KeyForge and unlock the vault once, then check that the entry has the site's address and isn't archived.",
                        ),
                    ),
                    Block::Note(
                        "eyeoff",
                        t(
                            "L'écran ne montre que le logo pendant un enregistrement\u{a0}: c'est voulu. Le réglage s'appelle «\u{a0}Écran masqué pendant une capture\u{a0}», dans «\u{a0}Réglages → Confidentialité\u{a0}».",
                            "The screen only shows the logo while recording: that's on purpose. The setting is called “Écran masqué pendant une capture” (screen hidden while captured), in “Réglages → Confidentialité”.",
                        ),
                    ),
                    Block::Note(
                        "vault",
                        t(
                            "Le coffre est vide sur un nouvel iPhone\u{a0}: sans la synchronisation iCloud, coupée par défaut, il reste lié à l'ancien appareil. Activez-la sur l'ancien, avec «\u{a0}Mots de passe et trousseau\u{a0}» activé dans iCloud sur les deux, ou restaurez une sauvegarde.",
                            "The vault is empty on a new iPhone: without iCloud sync, off by default, it stays tied to the old device. Turn it on on the old one, with “Mots de passe et trousseau” (Passwords and Keychain) on in iCloud on both, or restore a backup.",
                        ),
                    ),
                    Block::Note(
                        "lifebuoy",
                        t(
                            "Le coffre ne s'ouvre plus\u{a0}: KeyForge dit pourquoi et propose des issues. Ne supprimez pas l'app\u{a0}: elle emporterait le coffre. «\u{a0}Partager un compte rendu\u{a0}» crée un texte sans aucun secret, à joindre à votre message.",
                            "The vault no longer opens: KeyForge says why and offers ways out. Don't delete the app: it would take the vault with it. “Partager un compte rendu” (share a report) creates a text with no secret in it, to attach to your message.",
                        ),
                    ),
                ],
            ),
            sec(
                "contact",
                t("Nous écrire", "Contact us"),
                vec![
                    Block::P(t(
                        "Une question, une idée, un bug\u{202f}? Ouvrez une issue sur le dépôt GitHub\u{a0}: c'est le moyen le plus rapide d'obtenir une réponse, et la réponse profite à tout le monde.",
                        "A question, an idea, a bug? Open an issue on the GitHub repository: it's the fastest way to get an answer, and the answer helps everyone.",
                    )),
                    Block::View(
                        a().class("btn btn--primary")
                            .href(format!("{REPO}/issues/new"))
                            .attr("target", "_blank")
                            .attr("rel", "noopener")
                            .child(icon("mail"))
                            .child(span().text(t("Ouvrir une issue", "Open an issue"))),
                    ),
                ],
            ),
        ],
    }
}

fn changelog(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    let release =
        |version: &'static str, date: &'static str, tag: &'static str, items: Vec<&'static str>| {
            div()
                .class("release")
                .child(
                    div()
                        .class("release__head")
                        .child(strong().class("release__v grad").text(version))
                        .child(span().class("pill__tag").text(tag))
                        .child(time().class("muted").text(date)),
                )
                .child(
                    ul().class("doc__list")
                        .children(items.into_iter().enumerate().map(|(i, s)| {
                            li().style(format!("--i:{i}"))
                                .child(icon("spark"))
                                .child(span().text(s))
                        })),
                )
        };
    Doc {
        icon: "bolt",
        kicker: t("Nouveautés", "What's new"),
        title: t(
            "Ce qui change, version après version.",
            "What changes, version after version.",
        ),
        lead: t(
            "L'historique de l'application iOS et de ce site. Pour être prévenu des prochaines versions, abonnez-vous au flux RSS du dépôt.",
            "The history of the iOS app and of this website. To hear about the next versions, subscribe to the repository's RSS feed.",
        ),
        description: t(
            "Les nouveautés de KeyForge\u{a0}: l'historique des versions de l'application iOS et du site.",
            "What's new in KeyForge: the version history of the iOS app and the website.",
        ),
        sections: vec![
            sec(
                "next",
                t("Et ensuite\u{202f}?", "What's next"),
                vec![
                    Block::P(t(
                        "La feuille de route dit ce qui est disponible en test et ce qu'il reste à faire avant la sortie sur l'App Store.",
                        "The roadmap says what is available for testing and what is left to do before the App Store release.",
                    )),
                    Block::View(page_link(l, PageKind::Roadmap, "route")),
                ],
            ),
            sec(
                "keyforge-2",
                t("KeyForge 2, l'app refaite", "KeyForge 2, the app rebuilt"),
                vec![Block::View(release(
                    "KeyForge 2",
                    t(
                        "Distribué en test par TestFlight",
                        "Distributed for testing through TestFlight",
                    ),
                    t("App", "App"),
                    vec![
                        t(
                            "Un nouveau cœur, écrit en Rust\u{a0}: le coffre devient une base où chaque entrée est chiffrée à part, titre et site compris.",
                            "A new core, written in Rust: the vault becomes a database where each entry is encrypted on its own, title and site included.",
                        ),
                        t(
                            "Bien plus que des identifiants\u{a0}: cartes, notes, codes de secours, clés d'API, clés SSH, certificats et documents, dans un ou plusieurs coffres.",
                            "Much more than logins: cards, notes, recovery codes, API keys, SSH keys, certificates and documents, in one or several vaults.",
                        ),
                        t(
                            "Corbeille de trente jours, archives, étiquettes, dossiers et historique de vingt versions par entrée.",
                            "Thirty-day trash, archives, tags, folders and a history of twenty versions per entry.",
                        ),
                        t(
                            "Passkeys créées et gardées dans KeyForge, puis proposées par iOS à la connexion.",
                            "Passkeys created and kept in KeyForge, then offered by iOS when you sign in.",
                        ),
                        t(
                            "Un accueil qui montre votre score de sécurité, explique chaque point perdu et mène à ce qu'il faut corriger.",
                            "A home screen that shows your security score, explains every lost point and leads to what needs fixing.",
                        ),
                        t(
                            "Neuf modes de génération, dont les clés d'API, les jetons, les codes de secours et les modèles.",
                            "Nine generator modes, including API keys, tokens, recovery codes and templates.",
                        ),
                        t(
                            "Identités\u{a0}: clés SSH et de signature, certificats, identités Brocolis 🥦, à renouveler ou à révoquer.",
                            "Identities: SSH and signing keys, certificates, Brocolis 🥦 identities, to renew or revoke.",
                        ),
                        t(
                            "Partage avec des contacts dont vous comparez l'empreinte\u{a0}: un texte, une entrée ou un fichier.",
                            "Sharing with contacts whose fingerprint you compare: a text, an entry or a file.",
                        ),
                        t(
                            "Espace développeur\u{a0}: secrets par projet et par environnement, import et export .env.",
                            "Developer space: secrets by project and environment, .env import and export.",
                        ),
                        t(
                            "Sauvegardes .keyforge complètes ou choisies, vérifiables sans restaurer, avec un aperçu avant de restaurer. Import depuis d'autres gestionnaires.",
                            "Complete or chosen .keyforge backups, verifiable without restoring, with a preview before restoring. Import from other managers.",
                        ),
                        t(
                            "Trois niveaux de confidentialité, et une page qui dit ce qui protège quoi.",
                            "Three privacy levels, and a page that says what protects what.",
                        ),
                        t(
                            "Synchronisation iCloud entrée par entrée, toujours en option. Les clés du coffre restent sur l'appareil.",
                            "iCloud sync, entry by entry, still optional. The vault's keys stay on the device.",
                        ),
                        t(
                            "Vos propres profils de générateur, des modèles de fiche, et les QR codes lus aussi dans une image.",
                            "Your own generator profiles, entry templates, and QR codes read from a picture too.",
                        ),
                        t(
                            "Rappels d'échéance en option, claviers tiers refusés par défaut, et un remplissage automatique qui se couvre quand l'écran est enregistré.",
                            "Optional expiry reminders, third-party keyboards refused by default, and an AutoFill screen that covers itself while the screen is recorded.",
                        ),
                        t(
                            "Cinq onglets sur iPhone\u{202f}; sur iPad, une barre latérale, avec la liste et la fiche côte à côte.",
                            "Five tabs on iPhone; on iPad, a sidebar, with the list and the entry side by side.",
                        ),
                        t(
                            "Le coffre de KeyForge 1 est repris, puis relu\u{a0}: l'ancien reste en place tant que le nouveau n'a pas fait ses preuves.",
                            "The KeyForge 1 vault is carried over, then read back: the old one stays in place until the new one has proved itself.",
                        ),
                    ],
                ))],
            ),
            sec(
                "app-1-0",
                t("KeyForge 1, la première app", "KeyForge 1, the first app"),
                vec![Block::View(release(
                    "KeyForge 1",
                    t(
                        "Remplacé par KeyForge 2 dans la version de test",
                        "Replaced by KeyForge 2 in the test version",
                    ),
                    t("App", "App"),
                    vec![
                        t(
                            "Générateur de mots de passe (4 à 128 caractères), phrases de passe (3 à 20 mots), codes PIN et charabia.",
                            "Password (4 to 128 characters), passphrase (3 to 20 words), PIN and gibberish generator.",
                        ),
                        t(
                            "Coffre dans le Trousseau iOS, verrouillé par Face ID, Touch ID ou le code.",
                            "Vault in the iOS Keychain, locked by Face ID, Touch ID or passcode.",
                        ),
                        t(
                            "Remplissage automatique dans Safari et dans les apps\u{202f}; sur iOS 26.2 et plus récent, enregistrement des nouveaux identifiants.",
                            "AutoFill in Safari and in apps; on iOS 26.2 and later, new logins can be saved too.",
                        ),
                        t(
                            "Codes de validation à usage unique, ajoutés par QR code et calculés sur l'appareil.",
                            "One-time verification codes, added by QR code and computed on the device.",
                        ),
                        t(
                            "Analyse de robustesse avec temps de cassage estimé.",
                            "Strength analysis with estimated time to crack.",
                        ),
                        t(
                            "Presse-papiers effacé automatiquement, écran flouté en arrière-plan.",
                            "Self-clearing clipboard, blurred screen in the background.",
                        ),
                        t(
                            "Partage post-quantique d'un secret (Brocolis 🥦 v4\u{a0}: X25519 + ML-KEM-768) et réception, avec une identité gardée dans le Trousseau.",
                            "Post-quantum sharing of a secret (Brocolis 🥦 v4: X25519 + ML-KEM-768) and receiving, with an identity kept in the Keychain.",
                        ),
                        t(
                            "Sauvegarde chiffrée du coffre au format Brocolis 🥦 (Argon2id + message v4).",
                            "Encrypted vault backup in the Brocolis 🥦 format (Argon2id + v4 message).",
                        ),
                        t(
                            "Transfert des identifiants vers l'app Mots de passe d'Apple ou un autre gestionnaire, sur iOS 26 et plus récent.",
                            "Transfer of your logins to Apple's Passwords app or to another manager, on iOS 26 and later.",
                        ),
                        t(
                            "Synchronisation du coffre par votre trousseau iCloud, en option et coupée par défaut\u{a0}: chiffrée de bout en bout par Apple, le coffre restant scellé par Brocolis 🥦.",
                            "Vault sync through your iCloud Keychain, optional and off by default: end-to-end encrypted by Apple, with the vault still sealed by Brocolis 🥦.",
                        ),
                        t(
                            "Découverte animée en trois écrans, thème «\u{a0}forge\u{a0}» clair ou sombre, barre latérale sur iPad.",
                            "Animated three-screen onboarding, light or dark “forge” theme, sidebar on iPad.",
                        ),
                    ],
                ))],
            ),
            sec(
                "site-0-2",
                t("Site 0.2 · post-quantique", "Website 0.2 · post-quantum"),
                vec![Block::View(release(
                    "0.2.0",
                    t("Novembre 2026", "November 2026"),
                    t("Site", "Site"),
                    vec![
                        t(
                            "Échange post-quantique dans le navigateur\u{a0}: identité X25519 + ML-KEM-768, chiffrer pour un paquet de clés, déchiffrer (protocole v4 de Brocolis 🥦).",
                            "Post-quantum exchange in the browser: X25519 + ML-KEM-768 identity, encrypt to a key bundle, decrypt (Brocolis 🥦 v4 protocol).",
                        ),
                        t(
                            "Le scelleur à phrase produit des messages v4\u{202f}; les anciens scellés v1 s'ouvrent toujours.",
                            "The passphrase sealer produces v4 messages; older v1 sealed secrets still open.",
                        ),
                        t(
                            "Pages sécurité, confidentialité et FAQ mises à jour pour le post-quantique\u{202f}; dépendances à jour.",
                            "Security, privacy and FAQ pages updated for post-quantum; dependencies up to date.",
                        ),
                    ],
                ))],
            ),
            sec(
                "site-0-1",
                t("Site 0.1", "Website 0.1"),
                vec![Block::View(release(
                    "0.1.0",
                    t("Novembre 2026", "November 2026"),
                    t("Site", "Site"),
                    vec![
                        t(
                            "Site écrit avec Paquets\u{a0}: pages rendues par le serveur, îlots WebAssembly.",
                            "Website built with Paquets: server-rendered pages, WebAssembly islands.",
                        ),
                        t(
                            "Générateur et testeur de robustesse en direct, dans le navigateur.",
                            "Live generator and strength tester, in the browser.",
                        ),
                        t(
                            "Installable (PWA) et disponible hors ligne.",
                            "Installable (PWA) and available offline.",
                        ),
                        t(
                            "Scelleur de secrets à phrase (Argon2id + message Brocolis v4), dans le navigateur.",
                            "Passphrase secret sealer (Argon2id + Brocolis v4 message), in the browser.",
                        ),
                        t(
                            "En français et en anglais, thème clair et sombre.",
                            "In French and English, light and dark themes.",
                        ),
                    ],
                ))],
            ),
        ],
    }
}

/// Un bouton vers une autre page du site.
fn page_link(l: Lang, page: PageKind, ic: &'static str) -> Element {
    div().class("row").child(
        a().class("btn btn--ghost")
            .href(Route::new(l, page).path())
            .child(icon(ic))
            .child(span().text(page.label(l))),
    )
}

/// L'état d'une ligne : une forme et un mot, la couleur en plus.
fn state_badge(code: &'static str, ic: &'static str, label: &'static str) -> Element {
    span()
        .class(format!("state state--{code}"))
        .child(icon(ic))
        .child(span().text(label))
}

/// Une ligne de la feuille de route.
fn road_row(
    l: Lang,
    (id, ic): (&'static str, &'static str),
    (title, text): (Text, Text),
    badge: Element,
) -> Element {
    li().id(id)
        .class("road__row")
        .child(span().class("road__icon").child(icon(ic)))
        .child(h3().class("road__title").text(l.t(title.0, title.1)))
        .child(badge)
        .child(p().class("road__text").text(l.t(text.0, text.1)))
}

fn roadmap(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    let badge = |s: State| state_badge(s.code(), s.icon(), s.label(l));
    let legend = ul()
        .class("legend")
        .children(State::ALL.into_iter().filter(|s| s.is_used()).map(|s| {
            li().child(badge(s))
                .child(p().class("legend__text").text(s.meaning(l)))
        }));
    let group = |state: State, lead: &'static str| {
        state.is_used().then(|| {
            let rows = ROADMAP.iter().filter(|e| e.state == state).enumerate().map(
                |(i, e): (usize, &Entry)| {
                    road_row(l, (e.id, e.icon), (e.title, e.text), badge(state))
                        .attr("data-state", state.code())
                        .style(format!("--i:{i}"))
                },
            );
            sec(
                state.code(),
                state.label(l),
                vec![
                    Block::P(lead),
                    Block::View(ul().class("road").children(rows)),
                ],
            )
        })
    };
    let steps = STEPS.iter().enumerate().map(|(i, s)| {
        let badge = if s.done {
            state_badge("available", "state-full", t("Fait", "Done"))
        } else {
            state_badge("planned", "state-empty", t("À faire", "To do"))
        };
        road_row(l, (s.id, s.icon), (s.title, s.text), badge).style(format!("--i:{i}"))
    });
    let mut release = vec![
        Block::P(t(
            "Il reste trois étapes, dans cet ordre.",
            "Three steps remain, in this order.",
        )),
        Block::View(ol().class("road").children(steps)),
    ];
    if STEPS.iter().all(|s| !s.done) {
        release.push(Block::Note(
            "help",
            t(
                "Aucune de ces étapes n'est faite aujourd'hui. En particulier, KeyForge n'a pas encore été examiné par un auditeur indépendant.",
                "None of these steps is done today. In particular, KeyForge has not been examined by an independent auditor yet.",
            ),
        ));
    }
    Doc {
        icon: "route",
        kicker: t("Feuille de route", "Roadmap"),
        title: t(
            "Ce qui est là, ce qu'il reste à faire.",
            "What is here, what is left to do.",
        ),
        lead: t(
            "Où en est KeyForge, et ce qu'il reste à faire avant l'App Store.",
            "Where KeyForge stands, and what is left to do before the App Store.",
        ),
        description: t(
            "La feuille de route de KeyForge\u{a0}: ce qui est disponible en test et ce qu'il reste à faire avant l'App Store.",
            "The KeyForge roadmap: what is available for testing and what is left to do before the App Store.",
        ),
        sections: [
            Some(sec(
                "direction",
                t("Où va KeyForge", "Where KeyForge is going"),
                vec![
                    Block::P(t(
                        "KeyForge a commencé comme un générateur et un coffre de mots de passe. KeyForge 2 en fait l'endroit où vous gardez aussi vos passkeys, vos documents et vos clés.",
                        "KeyForge started as a password generator and vault. KeyForge 2 makes it the place where you also keep your passkeys, your documents and your keys.",
                    )),
                    Block::P(t(
                        "Le principe ne change pas\u{a0}: tout se passe sur votre appareil, sans compte ni serveur KeyForge. La synchronisation iCloud est gardée, en option et coupée par défaut.",
                        "The principle does not change: everything happens on your device, with no KeyForge account or server. iCloud sync is kept, optional and off by default.",
                    )),
                    Block::Note(
                        "map",
                        t(
                            "Cette page ne promet aucune date, et l'ordre peut changer. Chaque ligne porte son état.",
                            "This page promises no dates, and the order may change. Each line carries its state.",
                        ),
                    ),
                    Block::View(legend),
                ],
            )),
            group(
                State::Available,
                t(
                    "Voici ce que contient la version de test actuelle, distribuée par TestFlight. KeyForge n'est pas encore sur l'App Store.",
                    "Here is what the current test version contains, distributed through TestFlight. KeyForge is not on the App Store yet.",
                ),
            ),
            group(
                State::InProgress,
                t(
                    "Le travail a commencé. Rien de ce qui suit n'est encore dans la version de test.",
                    "Work has started. Nothing below is in the test version yet.",
                ),
            ),
            group(
                State::Planned,
                t(
                    "Rien de ce qui suit n'est encore dans la version de test.",
                    "Nothing below is in the test version yet.",
                ),
            ),
            Some(sec(
                "release",
                t(
                    "Avant la sortie sur l'App Store",
                    "Before the App Store release",
                ),
                release,
            )),
        ]
        .into_iter()
        .flatten()
        .collect(),
    }
}

fn swatch(name: &'static str, hex: &'static str, l: Lang) -> Element {
    button()
        .class("swatch")
        .attr("type", "button")
        .attr("data-copy", hex)
        .attr("data-cursor", l.t("Copier", "Copy"))
        .attr("aria-label", format!("{name} {hex}"))
        .child(
            span()
                .class("swatch__chip")
                .style(format!("background:{hex}")),
        )
        .child(strong().text(name))
        .child(code().text(hex))
        .child(span().class("swatch__done").child(icon("check")))
}

fn copy_block(text: &'static str, l: Lang) -> Element {
    div().class("copyblock").child(p().text(text)).child(
        button()
            .class("btn btn--ghost btn--sm")
            .attr("type", "button")
            .attr("data-copy", text)
            .child(icon("copy"))
            .child(span().class("copy-label").text(l.t("Copier", "Copy")))
            .child(span().class("copied-label").text(l.t("Copié", "Copied"))),
    )
}

fn press(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    Doc {
        icon: "news",
        kicker: t("Kit presse", "Press kit"),
        title: t(
            "Tout pour parler de KeyForge.",
            "Everything to write about KeyForge.",
        ),
        lead: t(
            "Le nom, les descriptions, le logo et les couleurs, prêts à copier ou à télécharger.",
            "The name, descriptions, logo and colours, ready to copy or download.",
        ),
        description: t(
            "Le kit presse de KeyForge\u{a0}: descriptions, logo, icône et couleurs de la marque.",
            "KeyForge's press kit: descriptions, logo, icon and brand colours.",
        ),
        sections: vec![
            sec(
                "name",
                t("Le nom", "The name"),
                vec![Block::P(t(
                    "KeyForge s'écrit en un mot, avec un K et un F majuscules. En capitales, le mot-symbole s'écrit KEYFORGE.",
                    "KeyForge is one word, with a capital K and F. In capitals, the wordmark reads KEYFORGE.",
                ))],
            ),
            sec(
                "descriptions",
                t("Les descriptions", "Descriptions"),
                vec![
                    Block::View(copy_block(
                        t(
                            "KeyForge forge vos mots de passe et garde tous vos secrets dans un coffre chiffré, derrière Face ID.",
                            "KeyForge forges your passwords and keeps all your secrets in an encrypted vault, behind Face ID.",
                        ),
                        l,
                    )),
                    Block::View(copy_block(
                        t(
                            "KeyForge est une app pour iPhone et iPad qui forge des mots de passe et garde identifiants, passkeys, codes de validation, cartes, documents, clés SSH et secrets de développeur dans un coffre chiffré, derrière Face ID. Elle remplit vos mots de passe dans Safari et vos apps, dresse un bilan de sécurité hors ligne, fait des sauvegardes que l'on peut vérifier et partage un secret chiffré en post-quantique. Sans compte, sans serveur, sans publicité. Synchronisation iCloud en option.",
                            "KeyForge is an iPhone and iPad app that forges passwords and keeps logins, passkeys, verification codes, cards, documents, SSH keys and developer secrets in an encrypted vault, behind Face ID. It fills in your passwords in Safari and your apps, runs an offline security checkup, makes backups you can verify and shares secrets encrypted post-quantum. No account, no server, no ads. Optional iCloud sync.",
                        ),
                        l,
                    )),
                ],
            ),
            sec(
                "facts",
                t("À savoir", "Key facts"),
                vec![Block::List(vec![
                    t(
                        "iPhone et iPad, iOS 17 ou plus récent. L'interface est en français.",
                        "iPhone and iPad, iOS 17 or later. The interface is in French.",
                    ),
                    t(
                        "Pas encore publiée\u{a0}: l'app est en test. La sortie sur l'App Store est prévue, sans date annoncée.",
                        "Not released yet: the app is in testing. The App Store release is planned, with no announced date.",
                    ),
                    t(
                        "Son code est public. Aucun audit indépendant n'a encore eu lieu.",
                        "Its code is public. No independent audit has taken place yet.",
                    ),
                    t(
                        "Un cœur écrit en Rust, une interface en SwiftUI, et le chiffrement post-quantique de Brocolis 🥦 pour le partage.",
                        "A core written in Rust, an interface in SwiftUI, and Brocolis 🥦 post-quantum encryption for sharing.",
                    ),
                ])],
            ),
            sec(
                "logo",
                t("Le logo et l'icône", "Logo and icon"),
                vec![
                    Block::View(
                        div()
                            .class("brand-assets")
                            .child(
                                div().class("brand-asset").child(logo("press")).child(
                                    a().class("btn btn--ghost btn--sm")
                                        .href("/assets/logo.svg")
                                        .attr("download", "keyforge-logo.svg")
                                        .child(icon("download"))
                                        .child(span().text("SVG")),
                                ),
                            )
                            .child(
                                div()
                                    .class("brand-asset")
                                    .child(
                                        img()
                                            .attr("src", "/icons/icon-512.png")
                                            .attr("alt", t("Icône de KeyForge", "KeyForge icon"))
                                            .attr("width", "120")
                                            .attr("height", "120"),
                                    )
                                    .child(
                                        a().class("btn btn--ghost btn--sm")
                                            .href("/icons/icon-512.png")
                                            .attr("download", "keyforge-icon-512.png")
                                            .child(icon("download"))
                                            .child(span().text("PNG 512")),
                                    ),
                            ),
                    ),
                    Block::Note(
                        "spark",
                        t(
                            "Gardez de l'espace autour du logo, ne le déformez pas et ne changez pas son dégradé.",
                            "Leave space around the logo, don't distort it and don't change its gradient.",
                        ),
                    ),
                ],
            ),
            sec(
                "colors",
                t("Les couleurs", "Colours"),
                vec![Block::View(
                    div()
                        .class("swatches")
                        .child(swatch(t("Encre", "Ink"), "#0B0A12", l))
                        .child(swatch(t("Braise", "Ember"), "#FF6B2C", l))
                        .child(swatch(t("Or", "Gold"), "#FFB547", l))
                        .child(swatch(t("Rose", "Pink"), "#FF2E7E", l))
                        .child(swatch(t("Violet", "Violet"), "#7C5CFF", l)),
                )],
            ),
            sec(
                "contact",
                t("Contact presse", "Press contact"),
                vec![Block::P(t(
                    "Pour une interview, une question ou un accès anticipé à l'app, écrivez-nous via une issue du dépôt GitHub en précisant «\u{a0}presse\u{a0}».",
                    "For an interview, a question or early access to the app, write to us through an issue on the GitHub repository, mentioning “press”.",
                ))],
            ),
        ],
    }
}

fn privacy(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    Doc {
        icon: "eyeoff",
        kicker: t("Confidentialité", "Privacy"),
        title: t(
            "Vos données restent chez vous.",
            "Your data stays with you.",
        ),
        lead: t(
            "La politique de confidentialité de l'application KeyForge et de ce site, en clair.",
            "The privacy policy of the KeyForge app and of this website, in plain words.",
        ),
        description: t(
            "Politique de confidentialité de KeyForge\u{a0}: aucune donnée collectée par l'app, synchronisation iCloud en option, aucun cookie ni traqueur sur le site.",
            "KeyForge privacy policy: no data collected by the app, optional iCloud sync, no cookies or trackers on the website.",
        ),
        sections: vec![
            sec(
                "summary",
                t("En résumé", "Summary"),
                vec![Block::List(vec![
                    t(
                        "L'application ne collecte aucune donnée et ne communique avec aucun serveur.",
                        "The app collects no data and talks to no server.",
                    ),
                    t(
                        "La synchronisation iCloud est une option, coupée par défaut\u{a0}: elle passe par votre compte Apple, jamais par l'éditeur.",
                        "iCloud sync is optional and off by default: it goes through your Apple Account, never through the publisher.",
                    ),
                    t(
                        "Le site n'utilise ni cookie, ni traqueur, ni outil de mesure d'audience.",
                        "The website uses no cookies, no trackers, no analytics.",
                    ),
                    t(
                        "Ce que vous tapez dans les outils du site reste dans votre navigateur.",
                        "What you type in the website's tools stays in your browser.",
                    ),
                ])],
            ),
            sec(
                "app",
                t("L'application", "The app"),
                vec![
                    Block::P(t(
                        "Par défaut, tout ce que vous rangez dans KeyForge (entrées, documents, clés, contacts de partage, journal) est enregistré uniquement sur votre appareil, dans le coffre chiffré de l'app. L'app ne transmet rien à l'éditeur ni à des tiers. Vos secrets ne sortent de KeyForge qu'à votre demande\u{a0}: quand vous copiez, remplissez, partagez, exportez ou sauvegardez, si vous activez la synchronisation iCloud, ou, sur iOS 26 et plus récent, si vous transférez vos identifiants vers l'app Mots de passe d'Apple ou un autre gestionnaire, dont les règles s'appliquent ensuite.",
                        "By default, everything you store in KeyForge (entries, documents, keys, sharing contacts, log) is kept only on your device, in the app's encrypted vault. The app sends nothing to the publisher or to third parties. Your secrets leave KeyForge only at your request: when you copy, fill in, share, export or back up, if you turn iCloud sync on, or, on iOS 26 and later, if you transfer your logins to Apple's Passwords app or another manager, whose own rules then apply.",
                    )),
                    Block::P(t(
                        "Une sauvegarde n'est créée que si vous la demandez\u{a0}: c'est un fichier chiffré sous votre phrase, que vous gardez où vous voulez. L'éditeur n'a ni le fichier, ni la phrase, et ne peut pas la retrouver. L'export en clair, lui, n'est pas protégé\u{a0}: l'app le dit avant de l'écrire.",
                        "A backup is only created when you ask for it: a file encrypted under your passphrase, kept wherever you choose. The publisher has neither the file nor the passphrase, and cannot recover it. The plaintext export, for its part, is not protected: the app says so before writing it.",
                    )),
                    Block::P(t(
                        "Pour que le remplissage automatique propose vos comptes, iOS reçoit le site et le nom d'utilisateur de chaque identifiant, code de validation et passkey, et les références techniques des passkeys\u{a0}: jamais un mot de passe, un code ou une clé privée. L'appareil photo ne sert qu'à lire un QR code. Face ID et Touch ID sont gérés par iOS\u{a0}: l'app ne voit ni votre visage, ni votre empreinte.",
                        "So that AutoFill can offer your accounts, iOS receives the site and username of each login, verification code and passkey, and the technical references of passkeys: never a password, a code or a private key. The camera is only used to read a QR code. Face ID and Touch ID are handled by iOS: the app sees neither your face nor your fingerprint.",
                    )),
                    Block::P(t(
                        "Les rappels d'échéance sont coupés par défaut, et l'app ne demande le droit d'envoyer des notifications que si vous les activez. iOS reçoit alors des jours et des phrases neutres, comme «\u{a0}Une échéance tombe dans une semaine\u{a0}»\u{a0}: ni titre, ni site, ni nom, ni nombre. Ces notifications sont préparées sur l'appareil et ne passent par aucun serveur.",
                        "Expiry reminders are off by default, and the app asks for permission to send notifications only if you turn them on. iOS then receives days and neutral sentences, such as “An expiry date falls in a week”: no title, site, name or number. These notifications are prepared on the device and go through no server.",
                    )),
                    Block::P(t(
                        "Avant sa sortie, l'app est distribuée en test par TestFlight, un service d'Apple. Si vous y participez, Apple peut transmettre à l'éditeur vos rapports de plantage, des données d'utilisation du test et les commentaires que vous envoyez, selon ses propres règles. N'y joignez jamais une capture d'écran qui montre un secret.",
                        "Before its release, the app is distributed for testing through TestFlight, an Apple service. If you take part, Apple may pass on to the publisher your crash reports, usage data about the test and the feedback you send, under its own rules. Never attach a screenshot that shows a secret.",
                    )),
                ],
            ),
            sec(
                "icloud",
                t("La synchronisation iCloud", "iCloud sync"),
                vec![
                    Block::P(t(
                        "Cette option est coupée par défaut. Si vous l'activez dans les réglages de KeyForge («\u{a0}Synchroniser avec iCloud\u{a0}»), elle vaut pour tous les appareils de votre compte où KeyForge est installé. KeyForge range alors dans votre trousseau iCloud, celui de votre compte Apple\u{a0}:",
                        "This option is off by default. If you turn it on in KeyForge's settings (“Synchroniser avec iCloud”, sync with iCloud), it applies to every device of your account that has KeyForge. KeyForge then places in your iCloud Keychain, the one of your own Apple Account:",
                    )),
                    Block::List(vec![
                        t(
                            "Vos coffres, leurs entrées (corbeille comprise) et vos projets. Les entrées emportent leurs secrets\u{a0}: mots de passe, codes, passkeys, cartes, clés SSH et certificats rangés dans le coffre. Chaque élément est scellé par KeyForge avant de partir.",
                            "Your vaults, their entries (trash included) and your projects. Entries take their secrets with them: passwords, codes, passkeys, cards, SSH keys and certificates stored in the vault. Each item is sealed by KeyForge before leaving.",
                        ),
                        t(
                            "Une clé réservée à la synchronisation, qui ouvre cette copie. Celles du coffre restent sur l'appareil.",
                            "A key reserved for syncing, which opens this copy. The vault's own keys stay on the device.",
                        ),
                        t(
                            "Quelques réglages, sans aucun secret\u{a0}: délai du presse-papiers, retours haptiques, mode et options du générateur.",
                            "A few settings, with no secret in them: clipboard delay, haptics, generator mode and options.",
                        ),
                        t(
                            "La trace des suppressions, pendant un an, pour que vos autres appareils les suivent.",
                            "A record of deletions, for a year, so that your other devices follow them.",
                        ),
                    ]),
                    Block::P(t(
                        "Les documents et fichiers joints, les identités et leurs clés privées, les contacts, l'historique, le journal et les sauvegardes restent sur chaque appareil.",
                        "Documents and attached files, identities and their private keys, contacts, history, the log and backups stay on each device.",
                    )),
                    Block::P(t(
                        "Apple chiffre le trousseau iCloud de bout en bout et iOS le transporte entre vos appareils. L'éditeur n'y a jamais accès\u{a0}: il n'existe ni compte ni serveur KeyForge. Comme la clé de cette copie est dans votre trousseau iCloud, elle vaut ce que vaut la sécurité de votre compte Apple.",
                        "Apple encrypts the iCloud Keychain end to end and iOS carries it between your devices. The publisher never has access to it: there is no KeyForge account or server. Since this copy's key is in your iCloud Keychain, it is only as safe as your Apple Account.",
                    )),
                    Block::P(t(
                        "Pour l'arrêter, coupez le même réglage sur l'un de vos appareils\u{a0}: les éléments et leur clé sont effacés d'iCloud pour tout le compte, et chaque appareil garde son coffre. La copie que KeyForge 1 a pu y laisser s'efface par un bouton de la même page. Si vous effacez le coffre dans l'app, elle vous propose d'effacer aussi la copie d'iCloud\u{202f}; vos autres appareils gardent le leur.",
                        "To stop it, turn the same setting off on any of your devices: the items and their key are erased from iCloud for the whole account, and every device keeps its own vault. The copy KeyForge 1 may have left there is erased with a button on the same page. If you erase the vault in the app, it offers to erase the iCloud copy too; your other devices keep theirs.",
                    )),
                ],
            ),
            sec(
                "cookies",
                t("Cookies et stockage local", "Cookies and local storage"),
                vec![Block::P(t(
                    "Le site ne dépose aucun cookie. Il garde seulement, dans le stockage de votre navigateur, votre choix de thème (clair ou sombre), le fait d'avoir déjà vu l'animation d'introduction, et, le temps de la session de l'onglet, l'identité post-quantique qui s'y crée (elle ne quitte jamais le navigateur et disparaît avec l'onglet). Le service worker met en cache les pages pour le mode hors ligne. Vous pouvez tout effacer depuis les réglages de votre navigateur.",
                    "The website sets no cookies. It only keeps, in your browser's storage, your theme choice (light or dark), whether you have already seen the intro animation, and, for the tab's session, the post-quantum identity created there (it never leaves the browser and disappears when the tab closes). The service worker caches pages for offline use. You can clear all of it from your browser's settings.",
                ))],
            ),
            sec(
                "hosting",
                t("Hébergement et journaux", "Hosting and logs"),
                vec![Block::P(t(
                    "Le site est hébergé par GitHub Pages (GitHub, Inc.). Comme tout hébergeur, celui-ci traite des journaux techniques (adresse IP, page demandée, date) nécessaires au fonctionnement et à la sécurité du service. L'éditeur ne les utilise pas pour mesurer l'audience ni pour vous profiler.",
                    "The website is hosted by GitHub Pages (GitHub, Inc.). Like any host, it processes technical logs (IP address, requested page, date) needed to run and secure the service. The publisher doesn't use them to measure audience or profile you.",
                ))],
            ),
            sec(
                "rights",
                t("Vos droits", "Your rights"),
                vec![Block::P(t(
                    "Conformément au RGPD, vous disposez d'un droit d'accès, de rectification et d'effacement. En dehors de ce que TestFlight peut lui transmettre, l'éditeur ne reçoit aucune donnée vous concernant de l'app ni du site\u{a0}: il n'y a en pratique rien à extraire ni à effacer de notre côté. Pour toute question, écrivez-nous via le dépôt GitHub\u{202f}; vous pouvez aussi saisir la CNIL.",
                    "Under the GDPR, you have rights of access, rectification and erasure. Apart from what TestFlight may pass on, the publisher receives no data about you from the app or the website: there is in practice nothing to extract or erase on our side. For any question, write to us through the GitHub repository; you can also contact the CNIL.",
                ))],
            ),
        ],
    }
}

fn terms(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    Doc {
        icon: "file",
        kicker: t("Conditions", "Terms"),
        title: t("Conditions d'utilisation.", "Terms of use."),
        lead: t(
            "Les règles du jeu, courtes et lisibles.",
            "The rules of the game, short and readable.",
        ),
        description: t(
            "Conditions d'utilisation de l'application KeyForge et de son site.",
            "Terms of use of the KeyForge app and its website.",
        ),
        sections: vec![
            sec(
                "purpose",
                t("Objet", "Purpose"),
                vec![Block::P(t(
                    "Ces conditions encadrent l'utilisation de l'application KeyForge et du site qui la présente. En les utilisant, vous les acceptez.",
                    "These terms govern the use of the KeyForge app and the website presenting it. By using them, you accept them.",
                ))],
            ),
            sec(
                "use",
                t("Utilisation", "Use"),
                vec![Block::P(t(
                    "KeyForge vous aide à créer, ranger et partager des secrets. Vous restez responsable de l'usage que vous en faites, de la sécurité de votre appareil et de la conservation d'une sauvegarde et de sa phrase.",
                    "KeyForge helps you create, store and share secrets. You remain responsible for how you use them, for your device's security and for keeping a backup and its passphrase.",
                ))],
            ),
            sec(
                "recovery",
                t("Pas de récupération possible", "No recovery possible"),
                vec![Block::Note(
                    "lock",
                    t(
                        "Vos secrets sont sur votre appareil, dans les sauvegardes que vous faites et, si vous activez la synchronisation, dans votre trousseau iCloud. L'éditeur n'y a jamais accès\u{a0}: il ne peut ni les récupérer après la perte, le vol ou l'effacement de l'appareil, ni retrouver la phrase d'une sauvegarde.",
                        "Your secrets are on your device, in the backups you make and, if you turn sync on, in your iCloud Keychain. The publisher never has access to them: it can neither recover them after the device is lost, stolen or erased, nor find a backup's passphrase.",
                    ),
                )],
            ),
            sec(
                "ip",
                t("Propriété intellectuelle", "Intellectual property"),
                vec![Block::P(t(
                    "Le nom, le logo, l'application et le site sont la propriété de leur auteur. Le code source est consultable sur GitHub dans les conditions de la licence du dépôt.",
                    "The name, logo, app and website belong to their author. The source code can be read on GitHub under the terms of the repository's licence.",
                ))],
            ),
            sec(
                "liability",
                t("Responsabilité", "Liability"),
                vec![Block::P(t(
                    "L'application et le site sont fournis «\u{a0}en l'état\u{a0}». L'éditeur s'efforce de les garder fiables et sûrs, sans pouvoir garantir l'absence totale d'erreur ou d'interruption.",
                    "The app and website are provided “as is”. The publisher strives to keep them reliable and safe, without being able to guarantee they are entirely free of errors or interruptions.",
                ))],
            ),
            sec(
                "law",
                t("Droit applicable", "Governing law"),
                vec![Block::P(t(
                    "Ces conditions sont régies par le droit français. Elles peuvent évoluer\u{202f}; la date de mise à jour figure en haut de cette page.",
                    "These terms are governed by French law. They may change; the update date appears at the top of this page.",
                ))],
            ),
        ],
    }
}

fn legal(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    Doc {
        icon: "scale",
        kicker: t("Mentions légales", "Legal notice"),
        title: t("Qui fait KeyForge.", "Who makes KeyForge."),
        lead: t(
            "Les informations légales sur l'éditeur et l'hébergeur de ce site.",
            "Legal information about the publisher and host of this website.",
        ),
        description: t(
            "Mentions légales du site KeyForge\u{a0}: éditeur, hébergeur, propriété intellectuelle.",
            "KeyForge website legal notice: publisher, host, intellectual property.",
        ),
        sections: vec![
            sec(
                "publisher",
                t("Éditeur", "Publisher"),
                vec![
                    Block::P(t(
                        "Ce site est édité par Maxime Nathan Lestage, à titre personnel. Directeur de la publication\u{a0}: Maxime Nathan Lestage.",
                        "This website is published by Maxime Nathan Lestage, in a personal capacity. Publication director: Maxime Nathan Lestage.",
                    )),
                    Block::P(t(
                        "Contact\u{a0}: via les issues du dépôt GitHub du projet.",
                        "Contact: through the issues of the project's GitHub repository.",
                    )),
                ],
            ),
            sec(
                "host",
                t("Hébergeur", "Host"),
                vec![Block::P(t(
                    "GitHub, Inc. (GitHub Pages), 88 Colin P. Kelly Jr. Street, San Francisco, CA 94107, États-Unis.",
                    "GitHub, Inc. (GitHub Pages), 88 Colin P. Kelly Jr. Street, San Francisco, CA 94107, United States.",
                ))],
            ),
            sec(
                "ip",
                t("Propriété intellectuelle", "Intellectual property"),
                vec![Block::P(t(
                    "Les textes, le logo, les illustrations et le code de ce site sont protégés. Toute reproduction non autorisée est interdite, sauf les éléments du kit presse, utilisables pour parler de KeyForge.",
                    "The texts, logo, illustrations and code of this website are protected. Any unauthorised reproduction is forbidden, except the press kit assets, which may be used to write about KeyForge.",
                ))],
            ),
            sec(
                "credits",
                t("Crédits", "Credits"),
                vec![Block::List(vec![
                    t(
                        "Site construit avec Paquets, en Rust et WebAssembly.",
                        "Website built with Paquets, in Rust and WebAssembly.",
                    ),
                    t(
                        "Chiffrement post-quantique fourni par Brocolis 🥦 (brocolis-proto\u{a0}: X25519 + ML-KEM-768).",
                        "Post-quantum encryption provided by Brocolis 🥦 (brocolis-proto: X25519 + ML-KEM-768).",
                    ),
                    t(
                        "Application iOS écrite en Swift et SwiftUI, sur un cœur en Rust. Les logiciels libres qu'elle emploie sont cités dans l'app («\u{a0}Réglages → Licences\u{a0}»).",
                        "iOS app written in Swift and SwiftUI, on a Rust core. The free software it uses is credited in the app (“Réglages → Licences”).",
                    ),
                    t(
                        "Icônes et illustrations dessinées pour KeyForge.",
                        "Icons and illustrations drawn for KeyForge.",
                    ),
                ])],
            ),
        ],
    }
}

fn accessibility(l: Lang) -> Doc {
    let t = |fr, en| l.t(fr, en);
    Doc {
        icon: "access",
        kicker: t("Accessibilité", "Accessibility"),
        title: t(
            "Un site et une app pour tout le monde.",
            "A website and an app for everyone.",
        ),
        lead: t(
            "Ce que nous faisons pour que KeyForge soit utilisable par chacun, et comment nous signaler un obstacle.",
            "What we do so that everyone can use KeyForge, and how to tell us about a barrier.",
        ),
        description: t(
            "Déclaration d'accessibilité de KeyForge\u{a0}: engagements, mesures prises et contact.",
            "KeyForge accessibility statement: commitments, measures taken and contact.",
        ),
        sections: vec![
            sec(
                "site",
                t("Sur ce site", "On this website"),
                vec![Block::List(vec![
                    t(
                        "Navigation complète au clavier, avec un lien d'évitement vers le contenu.",
                        "Full keyboard navigation, with a skip link to the content.",
                    ),
                    t(
                        "Les animations se calment quand votre système demande moins de mouvement.",
                        "Animations calm down when your system asks for reduced motion.",
                    ),
                    t(
                        "Le contenu est lisible sans JavaScript\u{a0}: les pages sont rendues par le serveur.",
                        "Content is readable without JavaScript: pages are rendered by the server.",
                    ),
                    t(
                        "Contrastes vérifiés en thème clair et sombre, textes redimensionnables.",
                        "Contrast checked in light and dark themes, resizable text.",
                    ),
                    t(
                        "Les résultats du générateur et du testeur sont annoncés aux lecteurs d'écran.",
                        "Generator and tester results are announced to screen readers.",
                    ),
                ])],
            ),
            sec(
                "app",
                t("Dans l'application", "In the app"),
                vec![Block::List(vec![
                    t(
                        "Dynamic Type\u{a0}: les textes suivent la taille choisie dans iOS.",
                        "Dynamic Type: text follows the size chosen in iOS.",
                    ),
                    t(
                        "VoiceOver\u{a0}: les boutons, les jauges et les erreurs se disent à voix haute, une valeur du coffre s'annonce par son nom, et un mot de passe s'épelle.",
                        "VoiceOver: buttons, gauges and errors are spoken aloud, a vault value is announced by its name, and a password is spelled out.",
                    ),
                    t(
                        "Contraste d'au moins 4,5 pour 1 pour le texte, en clair comme en sombre.",
                        "A contrast of at least 4.5 to 1 for text, in light and dark alike.",
                    ),
                    t(
                        "«\u{a0}Réduire les animations\u{a0}» est respecté.",
                        "“Reduce Motion” is respected.",
                    ),
                ])],
            ),
            sec(
                "feedback",
                t("Nous signaler un obstacle", "Report a barrier"),
                vec![Block::P(t(
                    "Si un élément vous bloque, dites-le-nous via une issue du dépôt GitHub\u{a0}: nous chercherons une solution et, en attendant, une autre façon d'accéder à l'information.",
                    "If something blocks you, tell us through an issue on the GitHub repository: we'll look for a fix and, meanwhile, another way to reach the information.",
                ))],
            ),
        ],
    }
}

fn not_found(ctx: &Ctx) -> Page {
    let t = |fr, en| ctx.t(fr, en);
    let content = html::main()
        .class("lost")
        .child(div().class("page-hero__bg").attr("aria-hidden", "true").child(div().class("blob blob--a")).child(div().class("blob blob--b")))
        .child(
            div()
                .class("wrap lost__inner")
                .child(
                    div()
                        .class("lost__art")
                        .attr("aria-hidden", "true")
                        .child(span().class("lost__digit").text("4"))
                        .child(span().class("lost__lock").child(icon("lock")))
                        .child(span().class("lost__digit").text("4"))
                        .child(span().class("lost__key").child(icon("key"))),
                )
                .child(split(h1, t("Cette clé n'ouvre aucune porte.", "This key opens no door.")))
                .child(p().class("lead").attr("data-reveal", "").text(t(
                    "La page demandée n'existe pas ou a changé d'adresse. Pas de panique\u{a0}: vos secrets, eux, n'ont pas bougé.",
                    "The page you asked for doesn't exist or has moved. Don't worry: your secrets haven't.",
                )))
                .child(
                    div()
                        .class("row center")
                        .attr("data-reveal", "")
                        .child(a().class("btn btn--primary").href(ctx.href(PageKind::Home)).attr("data-magnetic", "").child(span().text(t("Retour à l'accueil", "Back home"))).child(icon("arrow")))
                        .child(a().class("btn btn--ghost").href(ctx.href(PageKind::Help)).child(icon("lifebuoy")).child(span().text(t("Centre d'aide", "Help center")))),
                ),
        );
    layout(
        ctx,
        &format!("{} · KeyForge", PageKind::NotFound.label(ctx.lang())),
        t("Cette page n'existe pas.", "This page doesn't exist."),
        content,
    )
}

pub fn render(ctx: &Ctx) -> Page {
    let l = ctx.lang();
    let doc = match ctx.route.page {
        PageKind::Security => security(l),
        PageKind::Guide => guide(l),
        PageKind::Help => help(l),
        PageKind::Changelog => changelog(l),
        PageKind::Roadmap => roadmap(l),
        PageKind::Press => press(l),
        PageKind::Privacy => privacy(l),
        PageKind::Terms => terms(l),
        PageKind::Legal => legal(l),
        PageKind::Accessibility => accessibility(l),
        PageKind::Home | PageKind::NotFound => return not_found(ctx),
    };
    doc_page(ctx, doc)
}
