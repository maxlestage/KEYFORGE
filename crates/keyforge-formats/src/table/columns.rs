//! À quoi sert chaque colonne, selon l'app qui a écrit le fichier.

use super::reader::{DELIMITERS, Reader};
use crate::draft::truncate;
use crate::{FormatError, ImportLimits, Result, Source};

/// Ce que contient une colonne.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Title,
    Url,
    /// Plusieurs sites séparés par des virgules (Bitwarden).
    Urls,
    Username,
    Password,
    Notes,
    Otp,
    Folder,
    Favorite,
    Archived,
    /// Des étiquettes, et ce qui les sépare.
    Tags(&'static [char]),
    /// Le type de l'entrée (Bitwarden).
    Kind,
    /// Des champs libres `nom: valeur`, un par ligne (Bitwarden).
    Fields,
    /// Des dates Unix en millisecondes (Firefox).
    Created,
    PasswordChanged,
    /// L'adresse du formulaire (Firefox) : gardée si elle diffère du site.
    FormOrigin,
    /// La demande du mot de passe maître (Bitwarden).
    Reprompt,
    /// Une donnée sans équivalent : un champ libre au nom de la colonne.
    Extra,
    /// Une donnée propre à l'app d'origine, sans usage ailleurs (identifiant interne, date
    /// de dernière utilisation).
    Ignored,
}

/// Les colonnes d'un fichier reconnu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) source: Source,
    pub(crate) delimiter: u8,
    /// Le nom et le rôle de chaque colonne.
    pub(crate) columns: Vec<(String, Role)>,
    pub(crate) has_header: bool,
}

/// Les colonnes d'un CSV quelconque, désignées par leur rang à partir de 0. Une colonne qui
/// n'est pas désignée devient un champ libre de chaque entrée.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ColumnMap {
    /// Vrai si la première ligne donne le nom des colonnes.
    pub has_header: bool,
    /// Le titre.
    pub title: Option<usize>,
    /// Le site.
    pub url: Option<usize>,
    /// L'identifiant.
    pub username: Option<usize>,
    /// Le mot de passe.
    pub password: Option<usize>,
    /// Les notes.
    pub notes: Option<usize>,
    /// Le code de validation.
    pub otp: Option<usize>,
    /// Le dossier.
    pub folder: Option<usize>,
    /// Les étiquettes, séparées par des virgules ou des points-virgules.
    pub tags: Option<usize>,
    /// Favori.
    pub favorite: Option<usize>,
}

/// Une proposition de rôle pour un nom de colonne courant, en français ou en anglais.
fn common_role(name: &str) -> Option<Role> {
    Some(match name {
        "title" | "name" | "titre" | "nom" | "account" | "compte" | "service" => Role::Title,
        "url" | "website" | "web site" | "site" | "site web" | "login_uri" | "uri" | "adresse" | "urls" => {
            Role::Url
        }
        "username"
        | "user name"
        | "user"
        | "login"
        | "login_username"
        | "email"
        | "e-mail"
        | "identifiant"
        | "utilisateur"
        | "nom d'utilisateur"
        | "nom d’utilisateur" => Role::Username,
        "password" | "login_password" | "mot de passe" | "passe" | "pass" => Role::Password,
        "note" | "notes" | "notesplain" | "extra" | "comments" | "commentaire" | "commentaires"
        | "remarques" => Role::Notes,
        "otpauth" | "otp" | "totp" | "login_totp" | "otpsecret" | "otpurl" | "one-time password"
        | "code de validation" => Role::Otp,
        "folder" | "dossier" | "group" | "groupe" | "grouping" | "category" | "catégorie" => Role::Folder,
        "tags" | "étiquettes" => Role::Tags(&[',', ';']),
        "favorite" | "favourite" | "favori" | "fav" | "favorite status" => Role::Favorite,
        _ => return None,
    })
}

/// Le rôle d'une colonne dans un format connu.
fn role(source: Source, name: &str) -> Role {
    match (source, name) {
        (Source::Firefox, "guid" | "timelastused") => Role::Ignored,
        (Source::Firefox, "timecreated") => Role::Created,
        (Source::Firefox, "timepasswordchanged") => Role::PasswordChanged,
        (Source::Firefox, "formactionorigin") => Role::FormOrigin,
        (Source::BitwardenCsv, "login_uri") => Role::Urls,
        (Source::BitwardenCsv, "type") => Role::Kind,
        (Source::BitwardenCsv, "fields") => Role::Fields,
        (Source::BitwardenCsv, "reprompt") => Role::Reprompt,
        (Source::BitwardenCsv, "collections") => Role::Tags(&[',']),
        (Source::OnePassword, "archived" | "archived status") => Role::Archived,
        (Source::OnePassword, "tags") => Role::Tags(&[';', ',']),
        _ => common_role(name).unwrap_or(Role::Extra),
    }
}

/// L'app qui écrit ces en-têtes (en minuscules, sans blancs autour).
fn recognize(names: &[String]) -> Option<Source> {
    let has = |name: &str| names.iter().any(|known| known == name);
    let any = |list: &[&str]| list.iter().any(|name| has(name));
    if has("url") && has("username") && has("password") && any(&["httprealm", "formactionorigin"]) {
        Some(Source::Firefox)
    } else if has("name") && has("login_password") && has("login_username") {
        Some(Source::BitwardenCsv)
    } else if (has("title") && has("password") && any(&["username2", "otpsecret", "otpurl"]))
        // Les notes de Dashlane sont dans un fichier à part.
        || (names.len() == 2 && has("title") && has("note"))
    {
        Some(Source::Dashlane)
    } else if has("title")
        && has("password")
        && any(&[
            "website",
            "favorite",
            "favorite status",
            "archived",
            "archived status",
            "one-time password",
            "tags",
        ])
    {
        Some(Source::OnePassword)
    } else if has("title") && has("url") && has("username") && has("password") {
        Some(Source::ApplePasswords)
    } else if has("name") && has("url") && has("username") && has("password") {
        Some(Source::Chrome)
    } else {
        None
    }
}

fn normalize(name: &str) -> String {
    name.trim_matches(|c: char| c.is_whitespace() || c == '\u{FEFF}').to_lowercase()
}

/// La première ligne du fichier, sans lire le reste.
fn first_row(text: &str, delimiter: u8) -> Result<Vec<String>> {
    /// Une première ligne ne dépasse jamais cette taille, même sans en-têtes.
    const FIRST_ROW: usize = 1024 * 1024;
    let mut reader = Reader::new(truncate(text, FIRST_ROW).0, delimiter);
    let row = reader.next()?.ok_or(FormatError::Unrecognized)?;
    Ok(row.iter().map(|name| name.trim_matches('\u{FEFF}').trim().to_owned()).collect())
}

/// Reconnaît un CSV à ses en-têtes : casse, ordre des colonnes, marque d'ordre des octets et
/// séparateur indifférents.
pub(crate) fn detect(text: &str) -> Option<Layout> {
    DELIMITERS.into_iter().find_map(|delimiter| {
        let headers = first_row(text, delimiter).ok()?;
        let names: Vec<String> = headers.iter().map(|name| normalize(name)).collect();
        let source = recognize(&names)?;
        let mut seen = Vec::new();
        let columns = headers.into_iter().zip(&names).map(|(header, name)| {
            // Une colonne répétée n'écrase pas la première : elle devient un champ libre.
            let role = Some(role(source, name)).filter(|role| !seen.contains(role)).unwrap_or(Role::Extra);
            if !matches!(role, Role::Extra | Role::Ignored) {
                seen.push(role);
            }
            (header, role)
        });
        Some(Layout { source, delimiter, columns: columns.collect(), has_header: true })
    })
}

/// La première ligne d'un CSV quelconque, et le séparateur qui y trouve le plus de colonnes.
pub(super) fn guess_headers(text: &str) -> Result<(u8, Vec<String>)> {
    let mut best: Option<(u8, Vec<String>)> = None;
    let mut error = FormatError::Unrecognized;
    for delimiter in DELIMITERS {
        match first_row(text, delimiter) {
            Ok(row) if best.as_ref().is_none_or(|(_, known)| row.len() > known.len()) => {
                best = Some((delimiter, row));
            }
            Ok(_) => {}
            Err(reason) => error = reason,
        }
    }
    best.ok_or(error)
}

impl ColumnMap {
    /// Une proposition à partir du nom des colonnes, à montrer pour correction.
    pub fn guess(headers: &[String]) -> Self {
        let roles: Vec<_> = headers.iter().map(|name| common_role(&normalize(name))).collect();
        let find = |wanted: Role| roles.iter().position(|role| *role == Some(wanted));
        ColumnMap {
            has_header: roles.iter().any(Option::is_some),
            title: find(Role::Title),
            url: find(Role::Url),
            username: find(Role::Username),
            password: find(Role::Password),
            notes: find(Role::Notes),
            otp: find(Role::Otp),
            folder: find(Role::Folder),
            tags: roles.iter().position(|role| matches!(role, Some(Role::Tags(_)))),
            favorite: find(Role::Favorite),
        }
    }

    pub(super) fn layout(&self, text: &str) -> Result<Layout> {
        let (delimiter, headers) = guess_headers(text)?;
        let chosen = [
            (self.title, Role::Title),
            (self.url, Role::Url),
            (self.username, Role::Username),
            (self.password, Role::Password),
            (self.notes, Role::Notes),
            (self.otp, Role::Otp),
            (self.folder, Role::Folder),
            (self.tags, Role::Tags(&[',', ';'])),
            (self.favorite, Role::Favorite),
        ];
        let used = || chosen.iter().filter_map(|(index, role)| index.map(|index| (index, *role)));
        let useful = |role| {
            matches!(
                role,
                Role::Title | Role::Url | Role::Username | Role::Password | Role::Notes | Role::Otp
            )
        };
        if !used().any(|(_, role)| useful(role)) || used().any(|(index, _)| index >= headers.len()) {
            return Err(FormatError::MissingColumn);
        }
        debug_assert!(headers.len() <= ImportLimits::COLUMNS);
        let columns = headers.into_iter().enumerate().map(|(index, header)| {
            // Une colonne désignée deux fois sert au premier usage.
            let role = used().find(|(i, _)| *i == index).map_or(Role::Extra, |(_, role)| role);
            (if self.has_header { header } else { format!("Colonne {}", index + 1) }, role)
        });
        Ok(Layout {
            source: Source::GenericCsv,
            delimiter,
            columns: columns.collect(),
            has_header: self.has_header,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(header: &str) -> Option<Source> {
        detect(header).map(|layout| layout.source)
    }

    #[test]
    fn en_tetes_reconnus() {
        for (header, expected) in [
            ("Title,URL,Username,Password,Notes,OTPAuth", Source::ApplePasswords),
            ("\u{FEFF}title, url ,USERNAME,password,notes,otpauth\r\n", Source::ApplePasswords),
            ("\"Title\";\"URL\";\"Username\";\"Password\";\"Notes\";\"OTPAuth\"", Source::ApplePasswords),
            ("name,url,username,password,note", Source::Chrome),
            ("name,url,username,password", Source::Chrome),
            ("url\tusername\tpassword\tname", Source::Chrome),
            (
                "\"url\",\"username\",\"password\",\"httpRealm\",\"formActionOrigin\",\"guid\",\"timeCreated\",\"timeLastUsed\",\"timePasswordChanged\"",
                Source::Firefox,
            ),
            (
                "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp",
                Source::BitwardenCsv,
            ),
            ("Title,Url,Username,Password,OTPAuth,Favorite,Archived,Tags,Notes", Source::OnePassword),
            (
                "Title,Website,Username,Password,One-time password,Favorite status,Archived status,Tags,Notes",
                Source::OnePassword,
            ),
            ("username,username2,username3,title,password,note,url,category,otpSecret", Source::Dashlane),
            ("title,note", Source::Dashlane),
        ] {
            assert_eq!(source(header), Some(expected), "{header}");
        }
        for header in ["", "\n", "a,b,c", "site;mot de passe", "{\"items\":[]}", "[[BROCOLIS-CLE:v2:AA]]"] {
            assert_eq!(source(header), None, "{header}");
        }
    }

    #[test]
    fn proposition_et_verification() {
        let text = "Site;Identifiant;Mot de passe;Pays\na;b;c;d";
        let (_, headers) = guess_headers(text).unwrap();
        let map = ColumnMap::guess(&headers);
        assert_eq!((map.url, map.username, map.password, map.title), (Some(0), Some(1), Some(2), None));
        assert!(map.has_header);
        assert_eq!(map.layout(text).unwrap().columns[3], ("Pays".to_owned(), Role::Extra));
        let missing = ColumnMap { password: Some(4), ..ColumnMap::default() };
        assert_eq!(missing.layout(text), Err(FormatError::MissingColumn));
        assert_eq!(ColumnMap::default().layout(text), Err(FormatError::MissingColumn));
    }

    #[test]
    fn colonne_repetee() {
        let layout = detect("name,url,username,password,password").unwrap();
        assert_eq!(layout.columns[4].1, Role::Extra);
    }
}
