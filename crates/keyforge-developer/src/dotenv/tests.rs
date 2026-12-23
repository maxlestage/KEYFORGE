use super::*;
use proptest::prelude::*;

fn read(text: &str) -> Dotenv {
    let file = Dotenv::parse(text).unwrap();
    assert_eq!(file.render().expose(), text, "la relecture doit rendre les mêmes octets");
    file
}

fn values(text: &str) -> Vec<(String, String)> {
    read(text).entries().map(|e| (e.key().to_owned(), e.value().expose().to_owned())).collect()
}

fn value(text: &str) -> String {
    let file = read(text);
    assert_eq!(file.issues(), [], "{text:?}");
    file.get("K").unwrap().expose().to_owned()
}

fn issues(text: &str) -> Vec<(usize, IssueKind)> {
    read(text).issues().iter().map(|i| (i.line, i.kind.clone())).collect()
}

#[test]
fn valeurs_simples() {
    for (text, expected) in [
        ("K=v", "v"),
        ("K=", ""),
        ("K=\n", ""),
        ("K = v \n", "v"),
        ("  export   K=v\n", "v"),
        ("\texport\tK=v\n", "v"),
        ("K=deux mots  # note\n", "deux mots"),
        ("K=#fff\n", "#fff"),
        ("K=a#b\n", "a#b"),
        ("K= # note\n", ""),
        ("K=a=b==\n", "a=b=="),
        ("K=C:\\new\\table\n", "C:\\new\\table"),
        ("K=$AUTRE ${X}\n", "$AUTRE ${X}"),
        ("K=a'b\"c\n", "a'b\"c"),
        ("K=v\r", "v"),
        ("K=été 🥦\n", "été 🥦"),
    ] {
        assert_eq!(value(text), expected, "{text:?}");
    }
}

#[test]
fn guillemets() {
    for (text, expected) in [
        ("K=''", ""),
        ("K=\"\"", ""),
        ("K=' a # b '# note", " a # b "),
        ("K='a\\nb$X\"'\n", "a\\nb$X\""),
        (r#"K="a\nb\r\t\\\"\$\`""#, "a\nb\r\t\\\"$`"),
        (r#"K="\d\'\ é""#, r"\d\'\ é"),
        ("K=\"a # b\"   # note\n", "a # b"),
        ("K=\"$X\"\n", "$X"),
        ("K='-----BEGIN-----\nabc\n-----END-----\n'\nL=1\n", "-----BEGIN-----\nabc\n-----END-----\n"),
        ("K=\"a\r\nb\"\r\n", "a\nb"),
        ("K='a\r\nb'\r\n", "a\nb"),
        ("K=\"a\\\r\nb\"\r\n", "a\\\nb"),
    ] {
        assert_eq!(value(text), expected, "{text:?}");
    }
}

#[test]
fn fichier_complet() {
    let text =
        "\u{feff}# Boutique\r\n\r\nexport A=1\r\n  # ancienne : B=0\r\nB='2' # note\r\nC=\"3\r\n4\"\r\nD=5";
    assert_eq!(
        values(text),
        [("A", "1"), ("B", "2"), ("C", "3\n4"), ("D", "5")].map(|(k, v)| (k.to_owned(), v.to_owned()))
    );
    let file = read(text);
    assert!(file.issues().is_empty());
    assert_eq!(file.entries().map(Entry::is_exported).collect::<Vec<_>>(), [true, false, false, false]);
}

#[test]
fn problemes_signales() {
    use IssueKind::*;
    for (text, expected) in [
        ("juste du texte\n", vec![(1, MissingEquals)]),
        ("export K\n", vec![(1, MissingEquals)]),
        ("1K=v\n", vec![(1, InvalidKey)]),
        ("=v\n", vec![(1, InvalidKey)]),
        ("ma-cle=v\n", vec![(1, InvalidKey)]),
        ("clé=v\n", vec![(1, InvalidKey)]),
        ("A B=v\n", vec![(1, InvalidKey)]),
        ("K='abc\nL=1\n", vec![(1, UnterminatedQuote)]),
        ("K=\"abc\\\"\n", vec![(1, UnterminatedQuote)]),
        ("K='a'b\n", vec![(1, TextAfterQuote)]),
        ("K=\"a\" 'b'\n", vec![(1, TextAfterQuote)]),
        ("K=a\0b\n", vec![(1, InvalidValue)]),
        ("\n\nK=1\nL='a\nb'\nK=2\n", vec![(6, DuplicateKey { key: "K".into(), first_line: 3 })]),
    ] {
        assert_eq!(issues(text), expected, "{text:?}");
    }
    assert_eq!(issues(&format!("{}=v", "K".repeat(Limits::NAME + 1))), [(1, InvalidKey)]);
    assert_eq!(issues(&format!("K={}", "v".repeat(Limits::SECRET + 1))), [(1, InvalidValue)]);
}

#[test]
fn reprise_apres_une_erreur() {
    // Le guillemet oublié de A « se referme » sur celui de B : seule A est perdue.
    let text = "A=\"oubli\nB=\"ok\"\nC=1\n";
    assert_eq!(values(text), [("B", "ok"), ("C", "1")].map(|(k, v)| (k.to_owned(), v.to_owned())));
    assert_eq!(issues(text), [(1, IssueKind::TextAfterQuote)]);
}

#[test]
fn variable_nommee_export() {
    let expected = [("export".to_owned(), "1".to_owned())];
    assert_eq!(values("export=1\n"), expected);
    assert_eq!(values("export =1\n"), expected);
    assert_eq!(values("exporter=1\n"), [("exporter".to_owned(), "1".to_owned())]);
}

#[test]
fn le_dernier_doublon_l_emporte() {
    let mut file = read("K=1\nK=2\nK=3\n");
    assert_eq!(file.issues().len(), 2);
    assert_eq!(file.get("K").unwrap().expose(), "3");
    assert_eq!(file.variables().len(), 1);
    file.set("K", "4".into()).unwrap();
    assert_eq!(file.render().expose(), "K=1\nK=2\nK=4\n");
    assert_eq!((file.remove("K"), file.remove("K")), (Ok(true), Ok(false)));
    assert_eq!(file.render().expose(), "");
}

#[test]
fn modification_sans_toucher_au_reste() {
    let mut file = read("# tête\r\n export A = 1 # note\r\nB=\"x\"#collé\r\nC= # vide\r\nD=1");
    file.set("A", "deux mots".into()).unwrap();
    file.set("B", "y".into()).unwrap();
    file.set("C", "z".into()).unwrap();
    file.set("E", "l'un\nl'autre".into()).unwrap();
    file.push_comment("fin\nZ=1").unwrap();
    assert_eq!(
        file.render().expose(),
        "# tête\r\n export A = 'deux mots' # note\r\nB=y #collé\r\nC=z # vide\r\nD=1\r\n\
         E=\"l'un\\nl'autre\"\r\n# fin\r\n# Z=1\r\n"
    );
    assert_eq!(file.set("a-b", "x".into()), Err(DeveloperError::InvalidKey));
    assert_eq!(file.set("A", "a\0".into()), Err(DeveloperError::InvalidValue));
    assert_eq!(file.set("A", "x".repeat(Limits::SECRET + 1).into()), Err(DeveloperError::InvalidValue));
}

/// Le guillemet oublié d'une ligne ignorée ne doit pas se refermer sur ce qu'on écrit : la
/// variable ajoutée, ou une voisine, disparaîtrait à la relecture.
#[test]
fn guillemet_mal_ferme_et_modification() {
    type Change = fn(&mut Dotenv) -> Result<()>;
    let cases: [(&str, Change); 4] = [
        ("A='oubli\nC=1\n", |f| f.set("B", "#fff".into())),
        ("A='oubli\nB='x'\n", |f| f.set("B", " # y".into())),
        ("A='oubli\nB='y'\nC='#z'\n", |f| f.remove("B").map(|_| ())),
        ("A='oubli\n", |f| f.push_comment("fin '")),
    ];
    for (text, change) in cases {
        let mut file = read(text);
        assert_eq!(change(&mut file), Err(DeveloperError::BrokenQuote), "{text:?}");
        assert_eq!(file, read(text), "un refus ne change rien");
        // Une modification sans danger reste permise.
        file.set("D", "deux mots".into()).unwrap();
        let again = Dotenv::parse(file.render().expose()).unwrap();
        assert_eq!(again.variables(), file.variables());
    }
}

#[test]
fn ecriture_la_plus_portable() {
    for (value, expected) in [
        ("", "K=\n"),
        ("sk_live-1/2+3==", "K=sk_live-1/2+3==\n"),
        ("deux mots", "K='deux mots'\n"),
        ("$a`b\"c\\n#", "K='$a`b\"c\\n#'\n"),
        ("l'eau", "K=\"l'eau\"\n"),
        ("a\nb$c", "K=\"a\\nb\\$c\"\n"),
    ] {
        let mut file = Dotenv::new();
        file.set("K", value.into()).unwrap();
        assert_eq!(file.render().expose(), expected);
    }
}

#[test]
fn bornes_et_encodage() {
    assert_eq!(Dotenv::from_bytes(b"K=\xff"), Err(DeveloperError::NotUtf8));
    assert_eq!(Dotenv::from_bytes(b"\xff\xfeK\0=\0"), Err(DeveloperError::NotUtf8));
    assert_eq!(Dotenv::from_bytes(&vec![b' '; Dotenv::MAX_LEN + 1]), Err(DeveloperError::TooLarge));
    assert_eq!(Dotenv::parse(&"\n".repeat(Dotenv::MAX_LINES)), Err(DeveloperError::TooLarge));
    let mut full = Dotenv::parse(&"\n".repeat(Dotenv::MAX_LINES - 1)).unwrap();
    full.set("K", "v".into()).unwrap();
    assert_eq!(full.set("L", "v".into()), Err(DeveloperError::TooLarge));
    // Beaucoup de guillemets ouverts, de lignes longues : reste rapide.
    for line in ["K='", "K=\"", "K=\"\\", "K='a'b", "K= #"] {
        let text = format!("{line}\n").repeat(9_000) + &" ".repeat(500_000);
        read(&text);
    }
}

#[test]
fn aucun_secret_dans_debug_ni_dans_les_problemes() {
    let file = read("K=motsecret # motsecret\nmotsecret\nmot-secret=1\nK='motsecret\n");
    assert_eq!(file.issues().len(), 3);
    assert!(!format!("{file:?}").contains("motsecret"));
    assert!(file.issues().iter().all(|i| !i.kind.to_string().contains("secret")));
}

/// Des textes faits de ce qui a un sens dans un `.env`.
fn dotenv_like() -> impl Strategy<Value = String> {
    let token = prop::sample::select(vec![
        "K", "L", "=", "'", "\"", "\\", "\n", "\r\n", "\r", "#", " ", "\t", "export ", "$", "é", "\0", "n",
        "\u{feff}",
    ]);
    prop::collection::vec(token, 0..60).prop_map(|parts| parts.concat())
}

proptest! {
    #[test]
    fn tout_texte_est_rendu_a_l_identique(text in dotenv_like().boxed().prop_union("(?s:.){0,80}".boxed())) {
        let file = Dotenv::parse(&text).unwrap();
        let rendered = file.render();
        prop_assert_eq!(rendered.expose(), text);
    }

    #[test]
    fn aller_retour_des_valeurs(
        pairs in prop::collection::vec(("[A-Za-z_][A-Za-z0-9_]{0,8}", "[^\0]{0,40}|['\"\\\\\n\r\t #$`=a]{0,20}"), 0..8),
    ) {
        let mut file = Dotenv::new();
        let mut expected = BTreeMap::new();
        for (key, value) in pairs {
            file.set(&key, value.as_str().into()).unwrap();
            expected.insert(key, value);
        }
        let read = Dotenv::parse(file.render().expose()).unwrap();
        prop_assert!(read.issues().is_empty());
        let read: BTreeMap<String, String> =
            read.variables().iter().map(|(k, v)| ((*k).to_owned(), v.expose().to_owned())).collect();
        prop_assert_eq!(read, expected);
    }

    #[test]
    fn modifier_un_texte_quelconque(text in dotenv_like(), value in "[^\0]{0,20}|[ #'\"\\\\\n=a]{0,6}") {
        // Changer K ne change ni les autres variables, ni leur ordre.
        let mut file = Dotenv::parse(&text).unwrap();
        let others = |f: &Dotenv| -> Vec<(String, SecretString)> {
            f.entries().filter(|e| e.key() != "K").map(|e| (e.key().to_owned(), e.value().clone())).collect()
        };
        let before = others(&file);
        if let Err(error) = file.set("K", value.as_str().into()) {
            prop_assert_eq!(error, DeveloperError::BrokenQuote);
            prop_assert_eq!(file.render(), SecretString::from(text));
            return Ok(());
        }
        prop_assert_eq!(&others(&file), &before);
        prop_assert_eq!(file.get("K").unwrap().expose(), &value);
        let again = Dotenv::parse(file.render().expose()).unwrap();
        prop_assert_eq!(&others(&again), &before);
        prop_assert_eq!(again.get("K").unwrap().expose(), value);
        // La retirer non plus.
        if file.remove("K").is_ok() {
            let again = Dotenv::parse(file.render().expose()).unwrap();
            prop_assert_eq!((others(&again), again.get("K")), (before, None));
        }
    }
}

/// Trouvé par fuzzing : deux fichiers mis bout à bout, chacun avec sa marque.
#[test]
fn marques_d_ordre_des_octets_au_milieu() {
    let text = "\u{feff}A=1\n\u{feff}A=2\n\u{feff}\u{feff} export B=3\n\u{feff}# note\n";
    let mut file = Dotenv::parse(text).unwrap();
    assert_eq!(file.render().expose(), text);
    assert_eq!(file.get("A").unwrap().expose(), "2");
    assert_eq!(file.get("B").unwrap().expose(), "3");
    assert!(file.remove("A").unwrap());
    let read = Dotenv::parse(file.render().expose()).unwrap();
    assert_eq!((read.get("A"), read.variables()), (None, file.variables()));
}
