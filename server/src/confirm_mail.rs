//! The emails that carry the link to confirm an address, and the one to set a new
//! password, in the languages of the app.
//! The app sends its interface language (`language` when signing in or registering, and
//! with Resend email); without it, the request's `Accept-Language` decides, else English.
//! The button named in it is the app's own label for Verified!.

use axum::http::{header, HeaderMap};

/// The app's languages, as `ui/locales` names them.
const LANGUAGES: [&str; 12] = [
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
];

/// The language to write in: the app's own choice, else the first of `Accept-Language`
/// that the app speaks (`de-DE` is `de`, `pt-BR` is `pt-br`), else English.
pub fn language(chosen: &str, headers: &HeaderMap) -> &'static str {
    let accepted = headers
        .get(header::ACCEPT_LANGUAGE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    std::iter::once(chosen)
        .chain(
            accepted
                .split(',')
                .map(|tag| tag.split(';').next().unwrap_or_default()),
        )
        .find_map(known)
        .unwrap_or("en")
}

fn known(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().to_lowercase().replace('_', "-");
    if tag.is_empty() {
        return None;
    }
    let base = tag.split('-').next().unwrap_or_default();
    LANGUAGES
        .iter()
        .find(|l| **l == tag)
        .or_else(|| LANGUAGES.iter().find(|l| **l == base))
        .copied()
}

/// The subject and body of the email, with `link` in it.
pub fn confirm_email(language: &str, link: &str) -> (&'static str, String) {
    let (subject, created, open, ignore) = match language {
        "de" => (
            "Bestätige deine E-Mail-Adresse für Tinker",
            "Jemand hat mit dieser Adresse ein Tinker-Konto erstellt.",
            "Wenn du das warst, öffne diesen Link, bestätige und drücke dann in Tinker auf Bestätigt!:",
            "Wenn du es nicht warst, ignoriere diese Nachricht: Das Konto bleibt ohne Zugang zu den Modellen des Servers.",
        ),
        "de-formal" => (
            "Bestätigen Sie Ihre E-Mail-Adresse für Tinker",
            "Jemand hat mit dieser Adresse ein Tinker-Konto erstellt.",
            "Wenn Sie das waren, öffnen Sie diesen Link, bestätigen Sie und drücken Sie dann in Tinker auf Bestätigt!:",
            "Wenn Sie es nicht waren, ignorieren Sie diese Nachricht: Das Konto bleibt ohne Zugang zu den Modellen des Servers.",
        ),
        "es" => (
            "Confirma tu dirección de correo para Tinker",
            "Alguien ha creado una cuenta de Tinker con esta dirección.",
            "Si fuiste tú, abre este enlace y confirma; después pulsa ¡Verificado! en Tinker:",
            "Si no fuiste tú, ignora este mensaje: la cuenta sigue sin acceso a los modelos del servidor.",
        ),
        "es-formal" => (
            "Confirme su dirección de correo para Tinker",
            "Alguien ha creado una cuenta de Tinker con esta dirección.",
            "Si fue usted, abra este enlace y confirme; después pulse ¡Verificado! en Tinker:",
            "Si no fue usted, ignore este mensaje: la cuenta sigue sin acceso a los modelos del servidor.",
        ),
        "fr" => (
            "Confirmez votre adresse e-mail pour Tinker",
            "Quelqu'un a créé un compte Tinker avec cette adresse.",
            "Si c'était vous, ouvrez ce lien et confirmez, puis appuyez sur Vérifié ! dans Tinker :",
            "Si ce n'était pas vous, ignorez ce message : le compte reste sans accès aux modèles du serveur.",
        ),
        "fr-ca" => (
            "Confirmez votre adresse courriel pour Tinker",
            "Quelqu'un a créé un compte Tinker avec cette adresse.",
            "Si c'était vous, ouvrez ce lien et confirmez, puis appuyez sur Vérifié ! dans Tinker :",
            "Si ce n'était pas vous, ignorez ce message : le compte reste sans accès aux modèles du serveur.",
        ),
        "nl" => (
            "Bevestig je e-mailadres voor Tinker",
            "Iemand heeft met dit adres een Tinker-account gemaakt.",
            "Was jij dat? Open deze link, bevestig, en druk dan in Tinker op Bevestigd!:",
            "Was jij het niet? Negeer dit bericht: het account blijft zonder toegang tot de modellen van de server.",
        ),
        "nl-formal" => (
            "Bevestig uw e-mailadres voor Tinker",
            "Iemand heeft met dit adres een Tinker-account gemaakt.",
            "Was u dat? Open deze link, bevestig, en druk dan in Tinker op Bevestigd!:",
            "Was u het niet? Negeer dit bericht: het account blijft zonder toegang tot de modellen van de server.",
        ),
        "pt" => (
            "Confirme o seu endereço de email para o Tinker",
            "Alguém criou uma conta Tinker com este endereço.",
            "Se foi você, abra esta ligação e confirme; depois carregue em Verificado! no Tinker:",
            "Se não foi, ignore esta mensagem: a conta continua sem acesso aos modelos do servidor.",
        ),
        "pt-br" => (
            "Confirme seu endereço de e-mail para o Tinker",
            "Alguém criou uma conta do Tinker com este endereço.",
            "Se foi você, abra este link e confirme; depois clique em Verificado! no Tinker:",
            "Se não foi você, ignore esta mensagem: a conta continua sem acesso aos modelos do servidor.",
        ),
        "pt-informal" => (
            "Confirma o teu endereço de email para o Tinker",
            "Alguém criou uma conta Tinker com este endereço.",
            "Se foste tu, abre esta ligação e confirma; depois carrega em Verificado! no Tinker:",
            "Se não foste tu, ignora esta mensagem: a conta continua sem acesso aos modelos do servidor.",
        ),
        _ => (
            "Confirm your email address for Tinker",
            "Someone created a Tinker account with this address.",
            "If it was you, open this link and confirm, then press Verified! in Tinker:",
            "If it was not you, ignore this message: the account stays without access to the server's models.",
        ),
    };
    (
        subject,
        format!("{created}\n\n{open}\n\n{link}\n\n{ignore}"),
    )
}

/// The subject and body of the email that carries the link to set a new password.
pub fn reset_email(language: &str, link: &str) -> (&'static str, String) {
    let (subject, asked, open, ignore) = match language {
        "de" => (
            "Neues Passwort für Tinker festlegen",
            "Jemand hat für das Tinker-Konto mit dieser Adresse ein neues Passwort angefordert.",
            "Wenn du das warst, öffne diesen Link innerhalb einer Stunde und lege ein neues Passwort fest:",
            "Wenn du es nicht warst, ignoriere diese Nachricht: Dein Passwort bleibt, wie es ist.",
        ),
        "de-formal" => (
            "Neues Passwort für Tinker festlegen",
            "Jemand hat für das Tinker-Konto mit dieser Adresse ein neues Passwort angefordert.",
            "Wenn Sie das waren, öffnen Sie diesen Link innerhalb einer Stunde und legen Sie ein neues Passwort fest:",
            "Wenn Sie es nicht waren, ignorieren Sie diese Nachricht: Ihr Passwort bleibt, wie es ist.",
        ),
        "es" => (
            "Elige una nueva contraseña para Tinker",
            "Alguien ha pedido una nueva contraseña para la cuenta de Tinker con esta dirección.",
            "Si fuiste tú, abre este enlace antes de una hora y elige una nueva contraseña:",
            "Si no fuiste tú, ignora este mensaje: tu contraseña sigue igual.",
        ),
        "es-formal" => (
            "Elija una nueva contraseña para Tinker",
            "Alguien ha pedido una nueva contraseña para la cuenta de Tinker con esta dirección.",
            "Si fue usted, abra este enlace antes de una hora y elija una nueva contraseña:",
            "Si no fue usted, ignore este mensaje: su contraseña sigue igual.",
        ),
        "fr" => (
            "Choisissez un nouveau mot de passe pour Tinker",
            "Quelqu'un a demandé un nouveau mot de passe pour le compte Tinker de cette adresse.",
            "Si c'était vous, ouvrez ce lien dans l'heure et choisissez un nouveau mot de passe :",
            "Si ce n'était pas vous, ignorez ce message : votre mot de passe ne change pas.",
        ),
        "fr-ca" => (
            "Choisissez un nouveau mot de passe pour Tinker",
            "Quelqu'un a demandé un nouveau mot de passe pour le compte Tinker de cette adresse courriel.",
            "Si c'était vous, ouvrez ce lien dans l'heure et choisissez un nouveau mot de passe :",
            "Si ce n'était pas vous, ignorez ce courriel : votre mot de passe ne change pas.",
        ),
        "nl" => (
            "Kies een nieuw wachtwoord voor Tinker",
            "Iemand heeft een nieuw wachtwoord gevraagd voor het Tinker-account met dit adres.",
            "Was jij dat? Open deze link binnen een uur en kies een nieuw wachtwoord:",
            "Was jij het niet? Negeer dit bericht: je wachtwoord blijft hetzelfde.",
        ),
        "nl-formal" => (
            "Kies een nieuw wachtwoord voor Tinker",
            "Iemand heeft een nieuw wachtwoord gevraagd voor het Tinker-account met dit adres.",
            "Was u dat? Open deze link binnen een uur en kies een nieuw wachtwoord:",
            "Was u het niet? Negeer dit bericht: uw wachtwoord blijft hetzelfde.",
        ),
        "pt" => (
            "Escolha uma nova palavra-passe para o Tinker",
            "Alguém pediu uma nova palavra-passe para a conta Tinker com este endereço.",
            "Se foi você, abra esta ligação dentro de uma hora e escolha uma nova palavra-passe:",
            "Se não foi, ignore esta mensagem: a sua palavra-passe fica como está.",
        ),
        "pt-br" => (
            "Escolha uma nova senha para o Tinker",
            "Alguém pediu uma nova senha para a conta do Tinker com este endereço.",
            "Se foi você, abra este link dentro de uma hora e escolha uma nova senha:",
            "Se não foi você, ignore esta mensagem: sua senha continua a mesma.",
        ),
        "pt-informal" => (
            "Escolhe uma nova palavra-passe para o Tinker",
            "Alguém pediu uma nova palavra-passe para a conta Tinker com este endereço.",
            "Se foste tu, abre esta ligação dentro de uma hora e escolhe uma nova palavra-passe:",
            "Se não foste tu, ignora esta mensagem: a tua palavra-passe fica como está.",
        ),
        _ => (
            "Set a new password for Tinker",
            "Someone asked for a new password for the Tinker account with this address.",
            "If it was you, open this link within an hour and choose a new password:",
            "If it was not you, ignore this message: your password stays as it is.",
        ),
    };
    (
        subject,
        format!(
            "{asked}

{open}

{link}

{ignore}"
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn accepting(value: &str) -> HeaderMap {
        let mut h = HeaderMap::new();
        h.insert(header::ACCEPT_LANGUAGE, value.parse().unwrap());
        h
    }

    #[test]
    fn the_apps_choice_then_the_browsers_then_english() {
        let none = HeaderMap::new();
        assert_eq!(language("de-formal", &none), "de-formal");
        assert_eq!(language("", &accepting("pt-BR,pt;q=0.9")), "pt-br");
        assert_eq!(language("", &accepting("de-AT,en;q=0.5")), "de");
        assert_eq!(language("", &accepting("ja,fr-CA;q=0.8")), "fr-ca");
        assert_eq!(language("ja", &accepting("nl-BE")), "nl");
        assert_eq!(language("", &none), "en");
        assert_eq!(language("", &accepting("*")), "en");
    }

    #[test]
    fn every_language_has_its_own_email_with_the_link() {
        let mut subjects = std::collections::HashSet::new();
        for l in LANGUAGES {
            let (subject, body) = confirm_email(l, "https://x/v1/auth/verify?token=t");
            assert!(
                body.contains("\n\nhttps://x/v1/auth/verify?token=t\n\n"),
                "{l}: {body}"
            );
            subjects.insert(subject);
        }
        // fr and fr-ca, de and de-formal differ; nothing falls back to English unasked.
        assert_eq!(subjects.len(), LANGUAGES.len());
    }

    #[test]
    fn every_language_has_a_reset_email_with_the_link() {
        for l in LANGUAGES {
            let (subject, body) = reset_email(l, "https://x/v1/auth/reset?token=t");
            assert!(!subject.is_empty());
            assert!(
                body.contains(
                    "

https://x/v1/auth/reset?token=t

"
                ),
                "{l}: {body}"
            );
        }
    }
}
