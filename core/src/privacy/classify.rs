//! Which columns hold personal data. A column is judged by its name (in
//! English, Portuguese, Spanish, French, German and Dutch), by the table it is
//! in (a `name` in `customers` is a person's, in `products` it is not), by
//! what its values look like, and by the lists the user keeps in the
//! connector's settings, which win.

use super::detect;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Email,
    Phone,
    Name,
    Address,
    Postal,
    Id,
    Iban,
    Card,
    Ip,
    Birth,
    /// Free text (notes, comments): anything at all may be written there.
    Text,
    /// Protected by the user's list, or derived from a protected column.
    Value,
}

/// What happens to a protected value on its way to the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Treatment {
    /// A placeholder that stands for the value and turns back into it here.
    Token,
    /// Kept coarse: a postcode's first characters, a birth date's year.
    Generalize,
    /// Left out altogether.
    Withhold,
}

impl Category {
    pub fn tag(self) -> &'static str {
        match self {
            Category::Email => "email",
            Category::Phone => "phone",
            Category::Name => "name",
            Category::Address => "address",
            Category::Postal => "postal",
            Category::Id => "id",
            Category::Iban => "iban",
            Category::Card => "card",
            Category::Ip => "ip",
            Category::Birth => "birth",
            Category::Text => "text",
            Category::Value => "value",
        }
    }

    pub fn treatment(self) -> Treatment {
        match self {
            Category::Postal | Category::Birth => Treatment::Generalize,
            Category::Text => Treatment::Withhold,
            _ => Treatment::Token,
        }
    }

    /// How the schema tells the model what it will see in this column.
    pub fn label(self) -> &'static str {
        match self {
            Category::Postal => "generalized: first 3 characters",
            Category::Birth => "generalized: year only",
            Category::Text => "withheld",
            _ => "placeholder",
        }
    }
}

const EMAIL: &[&str] = &["email", "emails", "mail", "correio", "courriel"];
const PHONE: &[&str] = &[
    "phone",
    "phones",
    "telephone",
    "tel",
    "telefone",
    "telemovel",
    "telefono",
    "telefoon",
    "mobile",
    "cell",
    "cellphone",
    "movil",
    "handy",
    "fax",
    "gsm",
    "phonenumber",
    "mobil",
];
/// Always a person's name, whatever the table.
const NAME_ALWAYS: &[&str] = &[
    "firstname",
    "lastname",
    "surname",
    "surnames",
    "fullname",
    "username",
    "apelido",
    "apelidos",
    "apellido",
    "apellidos",
    "prenom",
    "vorname",
    "nachname",
    "voornaam",
    "achternaam",
    "middlename",
];
const NAME_WORDS: &[&str] = &["name", "names", "nome", "nombre", "nom", "naam"];
/// Words that make a `name` a person's: in the column or in its table.
const PERSON: &[&str] = &[
    "first",
    "last",
    "full",
    "given",
    "family",
    "middle",
    "maiden",
    "customer",
    "customers",
    "client",
    "clients",
    "cliente",
    "clientes",
    "user",
    "users",
    "utilizador",
    "utilizadores",
    "usuario",
    "usuarios",
    "employee",
    "employees",
    "funcionario",
    "funcionarios",
    "empleado",
    "empleados",
    "person",
    "persons",
    "people",
    "pessoa",
    "pessoas",
    "persona",
    "personas",
    "contact",
    "contacts",
    "contacto",
    "contactos",
    "contato",
    "contatos",
    "member",
    "members",
    "socio",
    "socios",
    "patient",
    "patients",
    "paciente",
    "pacientes",
    "student",
    "students",
    "aluno",
    "alunos",
    "alumno",
    "alumnos",
    "staff",
    "owner",
    "owners",
    "guest",
    "guests",
    "hospede",
    "hospedes",
    "kunde",
    "kunden",
    "klant",
    "klanten",
    "mitarbeiter",
    "medewerker",
    "medewerkers",
    "worker",
    "workers",
    "driver",
    "drivers",
    "author",
    "authors",
    "teacher",
    "teachers",
    "professor",
    "professores",
    "doctor",
    "doctors",
    "medico",
    "medicos",
    "buyer",
    "seller",
    "tenant",
    "tenants",
    "inquilino",
    "inquilinos",
    "beneficiary",
    "beneficiario",
    "holder",
    "titular",
    "responsavel",
    "responsable",
    "candidate",
    "candidates",
    "candidato",
    "candidatos",
    "lead",
    "leads",
    "subscriber",
    "subscribers",
    "account",
    "accounts",
];
const ADDRESS: &[&str] = &[
    "address",
    "addresses",
    "addr",
    "morada",
    "moradas",
    "endereco",
    "enderecos",
    "direccion",
    "domicilio",
    "adresse",
    "adres",
    "anschrift",
    "street",
    "rua",
    "calle",
    "strasse",
    "straat",
    "rue",
    "address1",
    "address2",
    "residencia",
    "localidade_morada",
];
const POSTAL: &[&str] = &[
    "zip",
    "zipcode",
    "postcode",
    "postal",
    "postalcode",
    "plz",
    "postleitzahl",
    "cp",
    "codpostal",
];
const ID: &[&str] = &[
    "nif",
    "nipc",
    "vat",
    "tin",
    "ssn",
    "nie",
    "dni",
    "cif",
    "bsn",
    "niss",
    "nss",
    "passport",
    "passaporte",
    "pasaporte",
    "taxid",
    "contribuinte",
    "steuernummer",
    "steuerid",
    "curp",
    "nationalid",
    "idcard",
    "cc_number_citizen",
    "bi",
    "rg",
    "cpf",
    "sofinummer",
];
/// Ids made of two words: `tax_id`, `cartao_cidadao`…
const ID_PAIRS: &[(&str, &str)] = &[
    ("tax", "id"),
    ("tax", "number"),
    ("tax", "no"),
    ("national", "id"),
    ("id", "card"),
    ("identity", "card"),
    ("social", "security"),
    ("seguranca", "social"),
    ("cartao", "cidadao"),
    ("citizen", "card"),
    ("numero", "contribuinte"),
    ("numero", "fiscal"),
    ("vat", "number"),
    ("driving", "licence"),
    ("driving", "license"),
    ("drivers", "license"),
    ("carta", "conducao"),
    ("documento", "identidad"),
];
const IBAN: &[&str] = &[
    "iban",
    "nib",
    "kontonummer",
    "rekeningnummer",
    "bankaccount",
    "accountnumber",
];
const IBAN_PAIRS: &[(&str, &str)] = &[
    ("account", "number"),
    ("bank", "account"),
    ("numero", "conta"),
    ("conta", "bancaria"),
    ("cuenta", "bancaria"),
    ("numero", "cuenta"),
];
const CARD: &[&str] = &["cardnumber", "creditcard", "pan"];
const CARD_PAIRS: &[(&str, &str)] = &[
    ("card", "number"),
    ("credit", "card"),
    ("cc", "number"),
    ("numero", "cartao"),
    ("numero", "tarjeta"),
];
const IP: &[&str] = &["ip", "ipaddress", "ipv4", "ipv6"];
const IP_PAIRS: &[(&str, &str)] = &[("ip", "address"), ("remote", "addr")];
const BIRTH: &[&str] = &[
    "birth",
    "birthday",
    "birthdate",
    "dob",
    "nascimento",
    "nacimiento",
    "geburtsdatum",
    "geboortedatum",
    "naissance",
    "datanascimento",
    "fechanacimiento",
];
const TEXT: &[&str] = &[
    "notes",
    "note",
    "notas",
    "nota",
    "comment",
    "comments",
    "comentario",
    "comentarios",
    "observacoes",
    "observacao",
    "observaciones",
    "observacion",
    "obs",
    "remarks",
    "remark",
    "bemerkung",
    "bemerkungen",
    "opmerking",
    "opmerkingen",
    "message",
    "messages",
    "mensagem",
    "mensagens",
    "mensaje",
    "mensajes",
    "body",
    "anotacoes",
    "anotacao",
    "diagnosis",
    "diagnostico",
    "complaint",
    "queixa",
    "reclamacao",
];

/// The words of an identifier, lower case and without accents:
/// `dataNascimento` and `DATA_NASCIMENTO` are both `["data", "nascimento"]`.
pub fn words(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_lower = false;
    for ch in name.chars() {
        let c = fold(ch);
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev_lower = false;
            continue;
        }
        // camelCase: a capital after a small letter starts a word.
        if ch.is_uppercase() && prev_lower && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        cur.extend(c.to_lowercase());
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn fold(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ç' | 'Ç' => 'c',
        'ñ' | 'Ñ' => 'n',
        'ß' => 's',
        _ => c,
    }
}

fn any(words: &[String], list: &[&str]) -> bool {
    words.iter().any(|w| list.contains(&w.as_str()))
}

fn pair(words: &[String], pairs: &[(&str, &str)]) -> bool {
    words
        .windows(2)
        .any(|w| pairs.iter().any(|(a, b)| w[0] == *a && w[1] == *b))
}

/// What a column holds, judged by its name and its table's.
pub fn by_name(table: Option<&str>, column: &str) -> Option<Category> {
    let w = words(column);
    if w.is_empty() {
        return None;
    }
    let joined: String = w.concat();
    let one = |list: &[&str]| any(&w, list) || list.contains(&joined.as_str());
    if one(EMAIL) || joined.contains("email") {
        return Some(Category::Email);
    }
    if one(IBAN) || pair(&w, IBAN_PAIRS) {
        return Some(Category::Iban);
    }
    if one(CARD) || pair(&w, CARD_PAIRS) {
        return Some(Category::Card);
    }
    if one(ID) || pair(&w, ID_PAIRS) {
        return Some(Category::Id);
    }
    if one(PHONE) || joined.contains("phone") {
        return Some(Category::Phone);
    }
    if one(BIRTH)
        || pair(
            &w,
            &[
                ("data", "nascimento"),
                ("date", "birth"),
                ("fecha", "nacimiento"),
            ],
        )
    {
        return Some(Category::Birth);
    }
    if one(IP) || pair(&w, IP_PAIRS) {
        return Some(Category::Ip);
    }
    if one(POSTAL)
        || pair(
            &w,
            &[("codigo", "postal"), ("cod", "postal"), ("post", "code")],
        )
    {
        return Some(Category::Postal);
    }
    if one(ADDRESS) {
        return Some(Category::Address);
    }
    if one(NAME_ALWAYS) {
        return Some(Category::Name);
    }
    if any(&w, NAME_WORDS) {
        let table_words = table.map(words).unwrap_or_default();
        if (w.len() > 1 && any(&w, PERSON)) || any(&table_words, PERSON) {
            return Some(Category::Name);
        }
    }
    if one(TEXT) {
        return Some(Category::Text);
    }
    None
}

/// What a column holds, judged by a sample of its text values: most of them
/// must be emails, IBANs, card or phone numbers, or tax numbers.
pub fn by_values<'a>(values: impl Iterator<Item = &'a str>) -> Option<Category> {
    let mut counts: Vec<(Category, usize)> = Vec::new();
    let mut seen = 0usize;
    for v in values.filter(|v| !v.trim().is_empty()).take(50) {
        seen += 1;
        if let Some(c) = detect::whole(v) {
            match counts.iter_mut().find(|(k, _)| *k == c) {
                Some((_, n)) => *n += 1,
                None => counts.push((c, 1)),
            }
        }
    }
    let (category, n) = counts.into_iter().max_by_key(|(_, n)| *n)?;
    // Three in five: a column of order numbers has the odd valid NIF by chance.
    (seen > 0 && n * 5 >= seen * 3).then_some(category)
}

/// A user's list of columns (`salary; customers.notes`), lower case.
pub fn parse_list(list: &str) -> Vec<String> {
    list.split([';', ',', '\n'])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Is the column named in `list` (as `column` or `table.column`)?
pub fn listed(list: &[String], table: Option<&str>, column: &str) -> bool {
    let column = column.to_lowercase();
    list.iter().any(|entry| match entry.rsplit_once('.') {
        Some((t, c)) => {
            c == column
                && table.is_some_and(|tb| {
                    tb.to_lowercase() == t || tb.to_lowercase().ends_with(&format!(".{t}"))
                })
        }
        None => *entry == column,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_identifiers_into_words() {
        assert_eq!(words("dataNascimento"), vec!["data", "nascimento"]);
        assert_eq!(words("DATA_NASCIMENTO"), vec!["data", "nascimento"]);
        assert_eq!(words("Telemóvel"), vec!["telemovel"]);
        assert_eq!(words("e-mail"), vec!["e", "mail"]);
    }

    #[test]
    fn judges_columns_by_name() {
        let c = |t: Option<&str>, n: &str| by_name(t, n);
        assert_eq!(c(None, "email"), Some(Category::Email));
        assert_eq!(c(None, "e_mail"), Some(Category::Email));
        assert_eq!(c(None, "Telemovel"), Some(Category::Phone));
        assert_eq!(c(None, "NIF"), Some(Category::Id));
        assert_eq!(c(None, "tax_id"), Some(Category::Id));
        assert_eq!(c(None, "iban"), Some(Category::Iban));
        assert_eq!(c(None, "data_nascimento"), Some(Category::Birth));
        assert_eq!(c(None, "codigo_postal"), Some(Category::Postal));
        assert_eq!(c(None, "morada"), Some(Category::Address));
        assert_eq!(c(None, "observacoes"), Some(Category::Text));
        assert_eq!(c(None, "first_name"), Some(Category::Name));
        assert_eq!(c(None, "apelido"), Some(Category::Name));
        // A name is a person's only in a table of people.
        assert_eq!(c(Some("clientes"), "nome"), Some(Category::Name));
        assert_eq!(c(Some("public.customers"), "name"), Some(Category::Name));
        assert_eq!(c(Some("products"), "name"), None);
        assert_eq!(c(None, "customer_name"), Some(Category::Name));
        assert_eq!(c(None, "product_name"), None);
        // Ordinary columns.
        for n in [
            "price",
            "quantity",
            "created_at",
            "description",
            "status",
            "id",
            "customer_id",
        ] {
            assert_eq!(c(Some("orders"), n), None, "{n}");
        }
    }

    #[test]
    fn judges_columns_by_values() {
        let emails = ["a@x.pt", "b@y.com", "", "c@z.org"];
        assert_eq!(by_values(emails.iter().copied()), Some(Category::Email));
        let cities = ["Lisboa", "Porto", "Faro"];
        assert_eq!(by_values(cities.iter().copied()), None);
        // One stray match in a column is not enough.
        let mixed = ["a@x.pt", "Porto", "Faro", "Braga"];
        assert_eq!(by_values(mixed.iter().copied()), None);
    }

    #[test]
    fn user_lists() {
        let list = parse_list("Salary; customers.Notes ,");
        assert_eq!(list, vec!["salary", "customers.notes"]);
        assert!(listed(&list, Some("staff"), "SALARY"));
        assert!(listed(&list, Some("customers"), "notes"));
        assert!(listed(&list, Some("public.customers"), "notes"));
        assert!(!listed(&list, Some("orders"), "notes"));
        assert!(!listed(&list, None, "notes"));
    }
}
