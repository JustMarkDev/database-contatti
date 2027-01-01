use regex::Regex;
use rusqlite::{Connection, params};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Flaws {
    pub(crate) disposable: bool,
    pub(crate) placeholder: bool,
    pub(crate) typo: bool,
}

impl Flaws {
    pub(crate) fn any(self) -> bool {
        self.disposable || self.placeholder || self.typo
    }
}

const DISPOSABLE_DOMAINS: [&str; 8] = [
    "10minutemail.com",
    "guerrillamail.com",
    "maildrop.cc",
    "mailinator.com",
    "sharklasers.com",
    "temp-mail.org",
    "tempmail.com",
    "yopmail.com",
];

const COMMON_DOMAINS: [&str; 16] = [
    "gmail.com",
    "hotmail.com",
    "hotmail.it",
    "outlook.com",
    "outlook.it",
    "yahoo.com",
    "yahoo.it",
    "libero.it",
    "tiscali.it",
    "tiscalinet.it",
    "virgilio.it",
    "fastwebnet.it",
    "interfree.it",
    "inwind.it",
    "istruzione.it",
    "giustizia.it",
];

const REAL_LOOKALIKES: [&str; 9] = [
    "email.com",
    "mail.com",
    "ymail.com",
    "libro.it",
    "liberi.it",
    "libera.it",
    "liberto.it",
    "hotmail.fr",
    "yahoo.fr",
];

static GLUED_LABEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:e-mail|mailto)[.:_-]*[\p{L}\p{N}]|email[.:_-]+[\p{L}\p{N}]|mail%3a|%20)")
        .expect("valid glued label regex")
});
static GLUED_PHONE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{6,}-?[a-z]{4,}").expect("valid glued phone regex"));
static GMAIL_LOCAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9]{6,30}$").expect("valid gmail regex"));

fn one_slip_apart(left: &str, right: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (left.chars().collect(), right.chars().collect());
    if a == b || a.len().abs_diff(b.len()) > 1 {
        return false;
    }
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[same..], &b[same..]);
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Less => a == &b[1..],
        std::cmp::Ordering::Greater => &a[1..] == b,
        std::cmp::Ordering::Equal => {
            a[1..] == b[1..] || (a.len() > 1 && a[0] == b[1] && a[1] == b[0] && a[2..] == b[2..])
        }
    }
}

pub(crate) fn intended_domain(domain: &str) -> Option<&'static str> {
    if COMMON_DOMAINS.contains(&domain) || REAL_LOOKALIKES.contains(&domain) {
        return None;
    }
    COMMON_DOMAINS
        .into_iter()
        .find(|common| one_slip_apart(domain, common))
}

fn garbled_local(local: &str, domain: &str) -> bool {
    if local.starts_with(|first: char| !first.is_alphanumeric() && first != '_')
        || GLUED_LABEL_RE.is_match(local)
        || GLUED_PHONE_RE.is_match(local)
    {
        return true;
    }
    match domain {
        "gmail.com" => {
            let base = local.split('+').next().unwrap_or_default();
            !GMAIL_LOCAL_RE.is_match(&base.replace('.', ""))
        }
        "istruzione.it" => local.starts_with(|first: char| first.is_ascii_digit()),
        _ => false,
    }
}

pub(crate) fn address_flaws(email: &str) -> Flaws {
    let email = email.trim().to_lowercase();
    let Some((local, domain)) = email.rsplit_once('@') else {
        return Flaws {
            typo: true,
            ..Flaws::default()
        };
    };
    Flaws {
        disposable: DISPOSABLE_DOMAINS.contains(&domain),
        placeholder: crate::discovery::is_placeholder_email(&email),
        typo: intended_domain(domain).is_some() || garbled_local(local, domain),
    }
}

pub(crate) fn without_glued_label(email: &str) -> &str {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:(?:e-mail|mailto)[.:_-]*|email[.:_-]+|-+)([\p{L}\p{N}][^@]*@)")
            .expect("valid label prefix regex")
    });
    let mut rest = email;
    while let Some(start) = LABEL
        .captures(rest)
        .and_then(|found| found.get(1))
        .map(|local| local.start())
    {
        rest = &rest[start..];
    }
    rest
}

pub(crate) fn flag_contacts(db: &Connection, scope: &str) -> Result<usize, String> {
    let changed = {
        let mut statement = db
            .prepare(&format!(
                "SELECT rowid,email,is_disposable,is_placeholder,is_typo_suspected \
                 FROM contacts {scope}"
            ))
            .map_err(|error| error.to_string())?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    address_flaws(row.get_ref(1)?.as_str()?),
                    Flaws {
                        disposable: row.get(2)?,
                        placeholder: row.get(3)?,
                        typo: row.get(4)?,
                    },
                ))
            })
            .map_err(|error| error.to_string())?;
        let mut changed = Vec::new();
        for row in rows {
            let (id, found, stored) = row.map_err(|error| error.to_string())?;
            if found != stored {
                changed.push((id, found));
            }
        }
        changed
    };
    let mut update = db
        .prepare(
            "UPDATE contacts SET is_disposable=?2,is_placeholder=?3,is_typo_suspected=?4
             WHERE rowid=?1",
        )
        .map_err(|error| error.to_string())?;
    for (id, flaws) in &changed {
        update
            .execute(params![id, flaws.disposable, flaws.placeholder, flaws.typo])
            .map_err(|error| error.to_string())?;
    }
    Ok(changed.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_addresses_are_recognised() {
        for email in [
            "persona@gmai.com",
            "persona@gmial.com",
            "persona@gmail.co",
            "persona@hotmil.com",
            "scuola@tiscail.it",
            "scuola@isrtuzione.it",
            "scuola@libero.lt",
            "e-mailangelaruotolo60@gmail.com",
            "email.prolococogollo@yahoo.it",
            "-cuoredierascs@gmail.com",
            "mail%3a8rgt.gemona@ana.it",
            "0803141265info@contactitalia.it",
            "5335615-luigiapettinato@gmail.com",
            "20luic848009@istruzione.it",
            "acqui@gmail.com",
            "comunita'@gmail.com",
        ] {
            assert!(address_flaws(email).typo, "{email}");
        }
        assert!(address_flaws("info@yopmail.com").disposable);
        assert!(address_flaws("esempio@esempio.com").placeholder);
    }

    #[test]
    fn good_addresses_are_left_alone() {
        for email in [
            "spic81600t@istruzione.it",
            "veneto@istruzione.it",
            "e-mail@riminilug.it",
            "email@scuola.it",
            "emailmarketing@azienda.it",
            "ist.rosetum@gmail.com",
            "nome.cognome+scuola@gmail.com",
            "info@email.it",
            "info@libro.it",
            "sezione@ana.it",
            "55100msq@live.it",
            "1circolo@libero.it",
            "_segreteria@scuola.it",
            "eduardo.d'amico1940@libero.it",
        ] {
            assert!(!address_flaws(email).any(), "{email}");
        }
    }

    #[test]
    fn labels_glued_to_an_address_are_removed() {
        for (raw, clean) in [
            ("e-mailangela60@gmail.com", "angela60@gmail.com"),
            ("E-mail.info@scuola.it", "info@scuola.it"),
            ("email.-elementare@libero.it", "elementare@libero.it"),
            ("-info@comune.it", "info@comune.it"),
            ("e-mail@riminilug.it", "e-mail@riminilug.it"),
            ("emailmarketing@azienda.it", "emailmarketing@azienda.it"),
        ] {
            assert_eq!(without_glued_label(raw), clean);
        }
    }

    #[test]
    fn stored_contacts_are_flagged_and_scored_down() {
        let db = crate::test_support::migrated_db();
        for (id, email) in [
            ("a", "angela.rossi@gmai.com"),
            ("b", "angela.rossi@gmail.com"),
        ] {
            db.execute(
                "INSERT INTO contacts(id,email,email_local_part,email_domain,email_tld,status,
                    validation_notes,source_file,category)
                 VALUES(?1,?2,'angela.rossi','gmail','.com','valid','[]','f.csv','Istruzione')",
                params![id, email],
            )
            .unwrap();
        }
        assert_eq!(flag_contacts(&db, "WHERE id='b'").unwrap(), 0);
        assert_eq!(flag_contacts(&db, "").unwrap(), 1);
        assert_eq!(flag_contacts(&db, "").unwrap(), 0);
        let score = |id: &str| -> i64 {
            db.query_row(
                "SELECT quality_score FROM contacts WHERE id=?1",
                params![id],
                |row| row.get(0),
            )
            .unwrap()
        };
        assert!(score("a") + 20 < score("b"));
    }
}
