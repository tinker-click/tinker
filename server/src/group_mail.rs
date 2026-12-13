//! The email that invites someone without an account to a group (`docs/GROUPS-DESIGN.md`
//! §3.3), in the languages of the app. It is sent in the inviter's name (`Mailer::send`),
//! carries what they wrote, then says how to get Tinker, which address and server to sign
//! up with, and where the invitation will be waiting. The language is the inviter's app's:
//! the invitee's is not known.

use tenkts_store::api::Releases;

struct Words {
    /// `{name}` invited you to `{group}`.
    subject: &'static str,
    /// `{name}`, `{email}`, `{group}`.
    intro: &'static str,
    steps: &'static str,
    download: &'static str,
    desktop: &'static str,
    phones_ios: &'static str,
    phones_android: &'static str,
    /// `{email}`, `{server}`.
    sign_up: &'static str,
    /// `{days}`.
    accept: &'static str,
    ignore: &'static str,
}

const EN: Words = Words {
    subject: "{name} invited you to {group} on Tinker",
    intro: "{name} ({email}) invited you to join the group \"{group}\" on Tinker.click, where its members share the apps they make and chat with each other.",
    steps: "To join:",
    download: "Download and install Tinker.click:",
    desktop: "Windows, macOS and Linux",
    phones_ios: "iPhone and iPad",
    phones_android: "Android",
    sign_up: "Open Tinker and create an account with this address, {email}, on the server {server}",
    accept: "Open Groups > Invitations and requests… and press Accept. The invitation waits for {days} days.",
    ignore: "If you do not want to join, ignore this email.",
};

const DE: Words = Words {
    subject: "{name} hat dich zu {group} auf Tinker eingeladen",
    intro: "{name} ({email}) hat dich eingeladen, der Gruppe „{group}“ auf Tinker.click beizutreten. Dort teilen die Mitglieder ihre Apps und chatten miteinander.",
    steps: "So trittst du bei:",
    download: "Lade Tinker.click herunter und installiere es:",
    desktop: "Windows, macOS und Linux",
    phones_ios: "iPhone und iPad",
    phones_android: "Android",
    sign_up: "Öffne Tinker und erstelle ein Konto mit dieser Adresse, {email}, auf dem Server {server}",
    accept: "Öffne Gruppen > Einladungen und Anfragen… und drücke auf Annehmen. Die Einladung wartet {days} Tage.",
    ignore: "Wenn du nicht beitreten möchtest, ignoriere diese E-Mail.",
};

const DE_FORMAL: Words = Words {
    subject: "{name} hat Sie zu {group} auf Tinker eingeladen",
    intro: "{name} ({email}) hat Sie eingeladen, der Gruppe „{group}“ auf Tinker.click beizutreten. Dort teilen die Mitglieder ihre Apps und chatten miteinander.",
    steps: "So treten Sie bei:",
    download: "Laden Sie Tinker.click herunter und installieren Sie es:",
    desktop: "Windows, macOS und Linux",
    phones_ios: "iPhone und iPad",
    phones_android: "Android",
    sign_up: "Öffnen Sie Tinker und erstellen Sie ein Konto mit dieser Adresse, {email}, auf dem Server {server}",
    accept: "Öffnen Sie Gruppen > Einladungen und Anfragen… und drücken Sie auf Annehmen. Die Einladung wartet {days} Tage.",
    ignore: "Wenn Sie nicht beitreten möchten, ignorieren Sie diese E-Mail.",
};

const ES: Words = Words {
    subject: "{name} te ha invitado a {group} en Tinker",
    intro: "{name} ({email}) te ha invitado a unirte al grupo «{group}» en Tinker.click, donde sus miembros comparten las apps que crean y chatean entre sí.",
    steps: "Para unirte:",
    download: "Descarga e instala Tinker.click:",
    desktop: "Windows, macOS y Linux",
    phones_ios: "iPhone y iPad",
    phones_android: "Android",
    sign_up: "Abre Tinker y crea una cuenta con esta dirección, {email}, en el servidor {server}",
    accept: "Abre Grupos > Invitaciones y solicitudes… y pulsa Aceptar. La invitación espera {days} días.",
    ignore: "Si no quieres unirte, ignora este correo.",
};

const ES_FORMAL: Words = Words {
    subject: "{name} le ha invitado a {group} en Tinker",
    intro: "{name} ({email}) le ha invitado a unirse al grupo «{group}» en Tinker.click, donde sus miembros comparten las apps que crean y chatean entre sí.",
    steps: "Para unirse:",
    download: "Descargue e instale Tinker.click:",
    desktop: "Windows, macOS y Linux",
    phones_ios: "iPhone y iPad",
    phones_android: "Android",
    sign_up: "Abra Tinker y cree una cuenta con esta dirección, {email}, en el servidor {server}",
    accept: "Abra Grupos > Invitaciones y solicitudes… y pulse Aceptar. La invitación espera {days} días.",
    ignore: "Si no desea unirse, ignore este correo.",
};

const FR: Words = Words {
    subject: "{name} vous a invité à {group} sur Tinker",
    intro: "{name} ({email}) vous a invité à rejoindre le groupe « {group} » sur Tinker.click, où ses membres partagent les apps qu'ils créent et discutent entre eux.",
    steps: "Pour le rejoindre :",
    download: "Téléchargez et installez Tinker.click :",
    desktop: "Windows, macOS et Linux",
    phones_ios: "iPhone et iPad",
    phones_android: "Android",
    sign_up: "Ouvrez Tinker et créez un compte avec cette adresse, {email}, sur le serveur {server}",
    accept: "Ouvrez Groupes > Invitations et demandes… et appuyez sur Accepter. L'invitation attend {days} jours.",
    ignore: "Si vous ne voulez pas le rejoindre, ignorez ce message.",
};

const FR_CA: Words = Words {
    subject: "{name} vous a invité à {group} sur Tinker",
    intro: "{name} ({email}) vous a invité à joindre le groupe « {group} » sur Tinker.click, où ses membres partagent les applis qu'ils créent et clavardent entre eux.",
    steps: "Pour le joindre :",
    download: "Téléchargez et installez Tinker.click :",
    desktop: "Windows, macOS et Linux",
    phones_ios: "iPhone et iPad",
    phones_android: "Android",
    sign_up: "Ouvrez Tinker et créez un compte avec cette adresse, {email}, sur le serveur {server}",
    accept: "Ouvrez Groupes > Invitations et demandes… et appuyez sur Accepter. L'invitation attend {days} jours.",
    ignore: "Si vous ne voulez pas le joindre, ignorez ce courriel.",
};

const NL: Words = Words {
    subject: "{name} heeft je uitgenodigd voor {group} op Tinker",
    intro: "{name} ({email}) heeft je uitgenodigd voor de groep ‘{group}’ op Tinker.click, waar de leden de apps die ze maken delen en met elkaar chatten.",
    steps: "Zo doe je mee:",
    download: "Download en installeer Tinker.click:",
    desktop: "Windows, macOS en Linux",
    phones_ios: "iPhone en iPad",
    phones_android: "Android",
    sign_up: "Open Tinker en maak een account met dit adres, {email}, op de server {server}",
    accept: "Open Groepen > Uitnodigingen en verzoeken… en druk op Accepteren. De uitnodiging wacht {days} dagen.",
    ignore: "Wil je niet meedoen? Negeer deze e-mail dan.",
};

const NL_FORMAL: Words = Words {
    subject: "{name} heeft u uitgenodigd voor {group} op Tinker",
    intro: "{name} ({email}) heeft u uitgenodigd voor de groep ‘{group}’ op Tinker.click, waar de leden de apps die ze maken delen en met elkaar chatten.",
    steps: "Zo doet u mee:",
    download: "Download en installeer Tinker.click:",
    desktop: "Windows, macOS en Linux",
    phones_ios: "iPhone en iPad",
    phones_android: "Android",
    sign_up: "Open Tinker en maak een account met dit adres, {email}, op de server {server}",
    accept: "Open Groepen > Uitnodigingen en verzoeken… en druk op Accepteren. De uitnodiging wacht {days} dagen.",
    ignore: "Wilt u niet meedoen? Negeer deze e-mail dan.",
};

const PT: Words = Words {
    subject: "{name} convidou-o para {group} no Tinker",
    intro: "{name} ({email}) convidou-o a juntar-se ao grupo «{group}» no Tinker.click, onde os membros partilham as apps que fazem e conversam entre si.",
    steps: "Para se juntar:",
    download: "Descarregue e instale o Tinker.click:",
    desktop: "Windows, macOS e Linux",
    phones_ios: "iPhone e iPad",
    phones_android: "Android",
    sign_up: "Abra o Tinker e crie uma conta com este endereço, {email}, no servidor {server}",
    accept: "Abra Grupos > Convites e pedidos… e carregue em Aceitar. O convite espera {days} dias.",
    ignore: "Se não quiser juntar-se, ignore este email.",
};

const PT_INFORMAL: Words = Words {
    subject: "{name} convidou-te para {group} no Tinker",
    intro: "{name} ({email}) convidou-te a juntares-te ao grupo «{group}» no Tinker.click, onde os membros partilham as apps que fazem e conversam entre si.",
    steps: "Para te juntares:",
    download: "Descarrega e instala o Tinker.click:",
    desktop: "Windows, macOS e Linux",
    phones_ios: "iPhone e iPad",
    phones_android: "Android",
    sign_up: "Abre o Tinker e cria uma conta com este endereço, {email}, no servidor {server}",
    accept: "Abre Grupos > Convites e pedidos… e carrega em Aceitar. O convite espera {days} dias.",
    ignore: "Se não te quiseres juntar, ignora este email.",
};

const PT_BR: Words = Words {
    subject: "{name} convidou você para {group} no Tinker",
    intro: "{name} ({email}) convidou você para entrar no grupo \"{group}\" no Tinker.click, onde os membros compartilham os apps que criam e conversam entre si.",
    steps: "Para entrar:",
    download: "Baixe e instale o Tinker.click:",
    desktop: "Windows, macOS e Linux",
    phones_ios: "iPhone e iPad",
    phones_android: "Android",
    sign_up: "Abra o Tinker e crie uma conta com este endereço, {email}, no servidor {server}",
    accept: "Abra Grupos > Convites e pedidos… e clique em Aceitar. O convite espera {days} dias.",
    ignore: "Se não quiser entrar, ignore este e-mail.",
};

fn words(language: &str) -> &'static Words {
    match language {
        "de" => &DE,
        "de-formal" => &DE_FORMAL,
        "es" => &ES,
        "es-formal" => &ES_FORMAL,
        "fr" => &FR,
        "fr-ca" => &FR_CA,
        "nl" => &NL,
        "nl-formal" => &NL_FORMAL,
        "pt" => &PT,
        "pt-informal" => &PT_INFORMAL,
        "pt-br" => &PT_BR,
        _ => &EN,
    }
}

/// What goes into one invitation email.
pub struct Invitation<'a> {
    pub inviter_name: &'a str,
    pub inviter_email: &'a str,
    pub group: &'a str,
    /// What the inviter wrote; may be empty.
    pub message: &'a str,
    pub to: &'a str,
    /// The server to sign up on, as the app is pointed at it.
    pub server: &'a str,
    /// Where each app is downloaded from, as `/v1/health` announces them.
    pub releases: &'a Releases,
    /// Where to get Tinker when no release is announced.
    pub site: &'a str,
    pub days: i64,
}

/// The subject (one line, at most 200 characters) and body of the email.
pub fn invitation_email(language: &str, inv: &Invitation) -> (String, String) {
    let w = words(language);
    let name = if inv.inviter_name.trim().is_empty() {
        inv.inviter_email
    } else {
        inv.inviter_name.trim()
    };
    let fill = |s: &str| {
        s.replace("{name}", name)
            .replace("{email}", inv.inviter_email)
            .replace("{group}", inv.group)
            .replace("{days}", &inv.days.to_string())
            .replace("{server}", inv.server)
    };
    let subject: String = fill(w.subject)
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect();
    let mut links = Vec::new();
    for (label, release) in [
        (w.desktop, &inv.releases.desktop),
        (w.phones_ios, &inv.releases.ios),
        (w.phones_android, &inv.releases.android),
    ] {
        if let Some(r) = release.as_ref().filter(|r| r.url.starts_with("https://")) {
            links.push(format!("   {label}: {}", r.url));
        }
    }
    if links.is_empty() {
        links.push(format!("   {}", inv.site));
    }
    let mut body = String::new();
    let message = inv.message.trim();
    if !message.is_empty() {
        body.push_str(message);
        body.push_str("\n\n—\n\n");
    }
    body.push_str(&fill(w.intro));
    body.push_str("\n\n");
    body.push_str(w.steps);
    body.push_str("\n\n1. ");
    body.push_str(w.download);
    body.push('\n');
    body.push_str(&links.join("\n"));
    body.push_str("\n\n2. ");
    // The invitee's own address goes in the sign-up step.
    body.push_str(
        &w.sign_up
            .replace("{email}", inv.to)
            .replace("{server}", inv.server),
    );
    body.push_str("\n\n3. ");
    body.push_str(&fill(w.accept));
    body.push_str("\n\n");
    body.push_str(w.ignore);
    (subject, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tenkts_store::api::Release;

    fn inv<'a>(releases: &'a Releases, message: &'a str) -> Invitation<'a> {
        Invitation {
            inviter_name: "Ann",
            inviter_email: "ann@x.co",
            group: "Chess club",
            message,
            to: "dan@y.org",
            server: "https://tenkts.test",
            releases,
            site: "https://tinker.click",
            days: 30,
        }
    }

    #[test]
    fn the_email_says_who_where_and_how() {
        let none = Releases::default();
        let (subject, body) = invitation_email("en", &inv(&none, "  Come play  "));
        assert_eq!(subject, "Ann invited you to Chess club on Tinker");
        assert!(
            body.starts_with("Come play\n\n—\n\nAnn (ann@x.co) invited you"),
            "{body}"
        );
        assert!(body.contains("   https://tinker.click"));
        assert!(body.contains("this address, dan@y.org, on the server https://tenkts.test"));
        assert!(body.contains("waits for 30 days"));
        assert!(!body.contains('{'), "every place is filled: {body}");

        let mut some = Releases::default();
        some.desktop = Some(Release {
            latest: "1.0".into(),
            url: "https://dl.example/desktop".into(),
            ..Default::default()
        });
        some.android = Some(Release {
            latest: "1.0".into(),
            url: "http://not-https".into(),
            ..Default::default()
        });
        let (_, body) = invitation_email("en", &inv(&some, ""));
        assert!(body.starts_with("Ann (ann@x.co)"));
        assert!(body.contains("Windows, macOS and Linux: https://dl.example/desktop"));
        assert!(!body.contains("not-https") && !body.contains("tinker.click\n"));
    }

    #[test]
    fn every_language_fills_every_place() {
        let none = Releases::default();
        for lang in [
            "en",
            "de",
            "de-formal",
            "es",
            "es-formal",
            "fr",
            "fr-ca",
            "nl",
            "nl-formal",
            "pt",
            "pt-br",
            "pt-informal",
        ] {
            let (subject, body) = invitation_email(lang, &inv(&none, "hi"));
            assert!(
                subject.contains("Ann") && subject.contains("Chess club"),
                "{lang}: {subject}"
            );
            for s in [&subject, &body] {
                assert!(!s.contains('{'), "{lang}: {s}");
            }
            assert!(
                body.contains("dan@y.org") && body.contains("ann@x.co") && body.contains("30"),
                "{lang}"
            );
        }
    }
}
