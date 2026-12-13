//! The words of the small pages the browser shows: the ones the emailed links open (confirm
//! an address, set a new password) and the end of a sign-in with Google, GitHub or Apple,
//! in the languages of the app. The emailed links carry the app's language (`lang`); the
//! other pages go by the browser's `Accept-Language` (see `confirm_mail::language`).
//! Buttons named here are the app's own labels (Verified!, Forgot password?, Resend email).

pub struct Words {
    pub link_dead: &'static str,
    pub verify_expired: &'static str,
    pub verify_resend: &'static str,
    pub verify_heading: &'static str,
    pub verify_yes: &'static str,
    pub verify_not_me: &'static str,
    pub confirmed_heading: &'static str,
    pub confirmed_body: &'static str,
    pub reset_heading: &'static str,
    pub new_password: &'static str,
    pub repeat_password: &'static str,
    pub set_password: &'static str,
    pub password_hint: &'static str,
    pub reset_expired: &'static str,
    pub passwords_differ: &'static str,
    /// `{n}`: the fewest characters.
    pub too_short: &'static str,
    /// `{n}`: the most characters.
    pub too_long: &'static str,
    pub reset_done_heading: &'static str,
    pub reset_done_body: &'static str,
    pub signin_failed: &'static str,
    pub callback_only: &'static str,
    pub try_again: &'static str,
    pub signin_heading: &'static str,
    pub shows_code: &'static str,
    pub sign_me_in: &'static str,
    pub code_not_mine: &'static str,
    pub signed_in_heading: &'static str,
    pub signed_in_body: &'static str,
    pub signin_gone: &'static str,
}

const EN: Words = Words {
    link_dead: "This link does not work",
    verify_expired: "It has expired or was already used. Sign in again in Tinker to get a new one.",
    verify_resend: "This link has expired or was already used. Press Resend email in Tinker to get a new one.",
    verify_heading: "Confirm your email address?",
    verify_yes: "Yes, it was me",
    verify_not_me: "If you did not create a Tinker account, close this page.",
    confirmed_heading: "Your address is confirmed",
    confirmed_body: "Go back to Tinker and press Verified!. You can close this page.",
    reset_heading: "Set a new password",
    new_password: "New password",
    repeat_password: "Repeat the new password",
    set_password: "Set the new password",
    password_hint: "At least 10 characters. Every computer signed in to this account signs in again with the new password.",
    reset_expired: "It has expired or was already used. Press Forgot password? on the sign-in card in Tinker to get a new one.",
    passwords_differ: "The two passwords are different.",
    too_short: "Use a password of at least {n} characters.",
    too_long: "Use a password of at most {n} characters.",
    reset_done_heading: "Your new password is set",
    reset_done_body: "Go back to Tinker and sign in with it. You can close this page.",
    signin_failed: "Sign-in failed",
    callback_only: "This page is only meant to be opened by the sign-in.",
    try_again: "You can close this page and try again in Tinker.",
    signin_heading: "Sign in to Tinker?",
    shows_code: "Does Tinker show this code?",
    sign_me_in: "Yes, sign me in",
    code_not_mine: "If you did not just start a sign-in in Tinker, or the code is different, close this page.",
    signed_in_heading: "You are signed in",
    signed_in_body: "Return to Tinker. You can close this page.",
    signin_gone: "This sign-in is unknown, expired or already used. Start it again in Tinker.",
};

const DE: Words = Words {
    link_dead: "Dieser Link funktioniert nicht",
    verify_expired: "Er ist abgelaufen oder wurde schon benutzt. Melde dich in Tinker erneut an, um einen neuen zu bekommen.",
    verify_resend: "Dieser Link ist abgelaufen oder wurde schon benutzt. Drücke in Tinker auf E-Mail erneut senden, um einen neuen zu bekommen.",
    verify_heading: "E-Mail-Adresse bestätigen?",
    verify_yes: "Ja, das war ich",
    verify_not_me: "Wenn du kein Tinker-Konto erstellt hast, schließe diese Seite.",
    confirmed_heading: "Deine Adresse ist bestätigt",
    confirmed_body: "Geh zurück zu Tinker und drücke auf Bestätigt!. Du kannst diese Seite schließen.",
    reset_heading: "Neues Passwort festlegen",
    new_password: "Neues Passwort",
    repeat_password: "Neues Passwort wiederholen",
    set_password: "Neues Passwort festlegen",
    password_hint: "Mindestens 10 Zeichen. Jeder Computer, der mit diesem Konto angemeldet ist, muss sich mit dem neuen Passwort erneut anmelden.",
    reset_expired: "Er ist abgelaufen oder wurde schon benutzt. Drücke in Tinker auf der Anmeldekarte auf Passwort vergessen?, um einen neuen zu bekommen.",
    passwords_differ: "Die beiden Passwörter sind verschieden.",
    too_short: "Verwende ein Passwort mit mindestens {n} Zeichen.",
    too_long: "Verwende ein Passwort mit höchstens {n} Zeichen.",
    reset_done_heading: "Dein neues Passwort ist festgelegt",
    reset_done_body: "Geh zurück zu Tinker und melde dich damit an. Du kannst diese Seite schließen.",
    signin_failed: "Anmeldung fehlgeschlagen",
    callback_only: "Diese Seite wird nur von der Anmeldung geöffnet.",
    try_again: "Du kannst diese Seite schließen und es in Tinker noch einmal versuchen.",
    signin_heading: "Bei Tinker anmelden?",
    shows_code: "Zeigt Tinker diesen Code?",
    sign_me_in: "Ja, melde mich an",
    code_not_mine: "Wenn du nicht gerade in Tinker eine Anmeldung begonnen hast oder der Code anders ist, schließe diese Seite.",
    signed_in_heading: "Du bist angemeldet",
    signed_in_body: "Kehre zu Tinker zurück. Du kannst diese Seite schließen.",
    signin_gone: "Diese Anmeldung ist unbekannt, abgelaufen oder wurde schon benutzt. Beginne sie in Tinker neu.",
};

const DE_FORMAL: Words = Words {
    verify_expired: "Er ist abgelaufen oder wurde schon benutzt. Melden Sie sich in Tinker erneut an, um einen neuen zu bekommen.",
    verify_resend: "Dieser Link ist abgelaufen oder wurde schon benutzt. Drücken Sie in Tinker auf E-Mail erneut senden, um einen neuen zu bekommen.",
    verify_not_me: "Wenn Sie kein Tinker-Konto erstellt haben, schließen Sie diese Seite.",
    confirmed_heading: "Ihre Adresse ist bestätigt",
    confirmed_body: "Gehen Sie zurück zu Tinker und drücken Sie auf Bestätigt!. Sie können diese Seite schließen.",
    reset_expired: "Er ist abgelaufen oder wurde schon benutzt. Drücken Sie in Tinker auf der Anmeldekarte auf Passwort vergessen?, um einen neuen zu bekommen.",
    too_short: "Verwenden Sie ein Passwort mit mindestens {n} Zeichen.",
    too_long: "Verwenden Sie ein Passwort mit höchstens {n} Zeichen.",
    reset_done_heading: "Ihr neues Passwort ist festgelegt",
    reset_done_body: "Gehen Sie zurück zu Tinker und melden Sie sich damit an. Sie können diese Seite schließen.",
    try_again: "Sie können diese Seite schließen und es in Tinker noch einmal versuchen.",
    sign_me_in: "Ja, anmelden",
    code_not_mine: "Wenn Sie nicht gerade in Tinker eine Anmeldung begonnen haben oder der Code anders ist, schließen Sie diese Seite.",
    signed_in_heading: "Sie sind angemeldet",
    signed_in_body: "Kehren Sie zu Tinker zurück. Sie können diese Seite schließen.",
    signin_gone: "Diese Anmeldung ist unbekannt, abgelaufen oder wurde schon benutzt. Beginnen Sie sie in Tinker neu.",
    ..DE
};

const ES: Words = Words {
    link_dead: "Este enlace no funciona",
    verify_expired: "Ha caducado o ya se usó. Vuelve a iniciar sesión en Tinker para recibir uno nuevo.",
    verify_resend: "Este enlace ha caducado o ya se usó. Pulsa Reenviar correo en Tinker para recibir uno nuevo.",
    verify_heading: "¿Confirmar tu dirección de correo?",
    verify_yes: "Sí, fui yo",
    verify_not_me: "Si no creaste una cuenta de Tinker, cierra esta página.",
    confirmed_heading: "Tu dirección está confirmada",
    confirmed_body: "Vuelve a Tinker y pulsa ¡Verificado!. Puedes cerrar esta página.",
    reset_heading: "Elige una nueva contraseña",
    new_password: "Nueva contraseña",
    repeat_password: "Repite la nueva contraseña",
    set_password: "Guardar la nueva contraseña",
    password_hint: "Al menos 10 caracteres. Cada ordenador con esta cuenta abierta tendrá que volver a iniciar sesión con la nueva contraseña.",
    reset_expired: "Ha caducado o ya se usó. Pulsa ¿Olvidaste la contraseña? en la tarjeta de inicio de sesión de Tinker para recibir uno nuevo.",
    passwords_differ: "Las dos contraseñas no coinciden.",
    too_short: "Usa una contraseña de al menos {n} caracteres.",
    too_long: "Usa una contraseña de {n} caracteres como máximo.",
    reset_done_heading: "Tu nueva contraseña está guardada",
    reset_done_body: "Vuelve a Tinker e inicia sesión con ella. Puedes cerrar esta página.",
    signin_failed: "No se pudo iniciar sesión",
    callback_only: "Esta página solo la abre el inicio de sesión.",
    try_again: "Puedes cerrar esta página y volver a intentarlo en Tinker.",
    signin_heading: "¿Iniciar sesión en Tinker?",
    shows_code: "¿Muestra Tinker este código?",
    sign_me_in: "Sí, iniciar sesión",
    code_not_mine: "Si no acabas de iniciar sesión en Tinker, o el código es distinto, cierra esta página.",
    signed_in_heading: "Has iniciado sesión",
    signed_in_body: "Vuelve a Tinker. Puedes cerrar esta página.",
    signin_gone: "Este inicio de sesión es desconocido, ha caducado o ya se usó. Empiézalo de nuevo en Tinker.",
};

const ES_FORMAL: Words = Words {
    verify_expired: "Ha caducado o ya se usó. Vuelva a iniciar sesión en Tinker para recibir uno nuevo.",
    verify_resend: "Este enlace ha caducado o ya se usó. Pulse Reenviar correo en Tinker para recibir uno nuevo.",
    verify_heading: "¿Confirmar su dirección de correo?",
    verify_not_me: "Si no creó una cuenta de Tinker, cierre esta página.",
    confirmed_heading: "Su dirección está confirmada",
    confirmed_body: "Vuelva a Tinker y pulse ¡Verificado!. Puede cerrar esta página.",
    reset_heading: "Elija una nueva contraseña",
    repeat_password: "Repita la nueva contraseña",
    reset_expired: "Ha caducado o ya se usó. Pulse ¿Olvidó la contraseña? en la tarjeta de inicio de sesión de Tinker para recibir uno nuevo.",
    too_short: "Use una contraseña de al menos {n} caracteres.",
    too_long: "Use una contraseña de {n} caracteres como máximo.",
    reset_done_heading: "Su nueva contraseña está guardada",
    reset_done_body: "Vuelva a Tinker e inicie sesión con ella. Puede cerrar esta página.",
    try_again: "Puede cerrar esta página y volver a intentarlo en Tinker.",
    code_not_mine: "Si no acaba de iniciar sesión en Tinker, o el código es distinto, cierre esta página.",
    signed_in_heading: "Ha iniciado sesión",
    signed_in_body: "Vuelva a Tinker. Puede cerrar esta página.",
    signin_gone: "Este inicio de sesión es desconocido, ha caducado o ya se usó. Empiécelo de nuevo en Tinker.",
    ..ES
};

const FR: Words = Words {
    link_dead: "Ce lien ne fonctionne pas",
    verify_expired: "Il a expiré ou a déjà servi. Reconnectez-vous dans Tinker pour en recevoir un nouveau.",
    verify_resend: "Ce lien a expiré ou a déjà servi. Appuyez sur Renvoyer l'e-mail dans Tinker pour en recevoir un nouveau.",
    verify_heading: "Confirmer votre adresse e-mail ?",
    verify_yes: "Oui, c'était moi",
    verify_not_me: "Si vous n'avez pas créé de compte Tinker, fermez cette page.",
    confirmed_heading: "Votre adresse est confirmée",
    confirmed_body: "Revenez dans Tinker et appuyez sur Vérifié !. Vous pouvez fermer cette page.",
    reset_heading: "Choisissez un nouveau mot de passe",
    new_password: "Nouveau mot de passe",
    repeat_password: "Répétez le nouveau mot de passe",
    set_password: "Enregistrer le nouveau mot de passe",
    password_hint: "Au moins 10 caractères. Chaque ordinateur connecté à ce compte devra se reconnecter avec le nouveau mot de passe.",
    reset_expired: "Il a expiré ou a déjà servi. Appuyez sur Mot de passe oublié ? sur la carte de connexion de Tinker pour en recevoir un nouveau.",
    passwords_differ: "Les deux mots de passe sont différents.",
    too_short: "Utilisez un mot de passe d'au moins {n} caractères.",
    too_long: "Utilisez un mot de passe d'au plus {n} caractères.",
    reset_done_heading: "Votre nouveau mot de passe est enregistré",
    reset_done_body: "Revenez dans Tinker et connectez-vous avec. Vous pouvez fermer cette page.",
    signin_failed: "La connexion a échoué",
    callback_only: "Cette page ne s'ouvre que lors d'une connexion.",
    try_again: "Vous pouvez fermer cette page et réessayer dans Tinker.",
    signin_heading: "Se connecter à Tinker ?",
    shows_code: "Tinker affiche-t-il ce code ?",
    sign_me_in: "Oui, me connecter",
    code_not_mine: "Si vous ne venez pas de lancer une connexion dans Tinker, ou si le code est différent, fermez cette page.",
    signed_in_heading: "Connexion réussie",
    signed_in_body: "Revenez dans Tinker. Vous pouvez fermer cette page.",
    signin_gone: "Cette connexion est inconnue, a expiré ou a déjà servi. Recommencez-la dans Tinker.",
};

const FR_CA: Words = Words {
    verify_resend: "Ce lien a expiré ou a déjà servi. Appuyez sur Renvoyer le courriel dans Tinker pour en recevoir un nouveau.",
    verify_heading: "Confirmer votre adresse courriel ?",
    ..FR
};

const NL: Words = Words {
    link_dead: "Deze link werkt niet",
    verify_expired: "Hij is verlopen of al gebruikt. Meld je opnieuw aan in Tinker om een nieuwe te krijgen.",
    verify_resend: "Deze link is verlopen of al gebruikt. Druk in Tinker op E-mail opnieuw sturen om een nieuwe te krijgen.",
    verify_heading: "Je e-mailadres bevestigen?",
    verify_yes: "Ja, dat was ik",
    verify_not_me: "Heb je geen Tinker-account gemaakt? Sluit dan deze pagina.",
    confirmed_heading: "Je adres is bevestigd",
    confirmed_body: "Ga terug naar Tinker en druk op Bevestigd!. Je kunt deze pagina sluiten.",
    reset_heading: "Kies een nieuw wachtwoord",
    new_password: "Nieuw wachtwoord",
    repeat_password: "Herhaal het nieuwe wachtwoord",
    set_password: "Nieuw wachtwoord instellen",
    password_hint: "Minstens 10 tekens. Elke computer die met dit account is aangemeld, moet opnieuw aanmelden met het nieuwe wachtwoord.",
    reset_expired: "Hij is verlopen of al gebruikt. Druk in Tinker op de aanmeldkaart op Wachtwoord vergeten? om een nieuwe te krijgen.",
    passwords_differ: "De twee wachtwoorden zijn verschillend.",
    too_short: "Gebruik een wachtwoord van minstens {n} tekens.",
    too_long: "Gebruik een wachtwoord van hoogstens {n} tekens.",
    reset_done_heading: "Je nieuwe wachtwoord is ingesteld",
    reset_done_body: "Ga terug naar Tinker en meld je ermee aan. Je kunt deze pagina sluiten.",
    signin_failed: "Aanmelden mislukt",
    callback_only: "Deze pagina wordt alleen door het aanmelden geopend.",
    try_again: "Je kunt deze pagina sluiten en het in Tinker opnieuw proberen.",
    signin_heading: "Aanmelden bij Tinker?",
    shows_code: "Toont Tinker deze code?",
    sign_me_in: "Ja, meld me aan",
    code_not_mine: "Ben je niet net in Tinker begonnen met aanmelden, of is de code anders? Sluit dan deze pagina.",
    signed_in_heading: "Je bent aangemeld",
    signed_in_body: "Ga terug naar Tinker. Je kunt deze pagina sluiten.",
    signin_gone: "Deze aanmelding is onbekend, verlopen of al gebruikt. Begin opnieuw in Tinker.",
};

const NL_FORMAL: Words = Words {
    verify_expired: "Hij is verlopen of al gebruikt. Meld u opnieuw aan in Tinker om een nieuwe te krijgen.",
    verify_heading: "Uw e-mailadres bevestigen?",
    verify_not_me: "Hebt u geen Tinker-account gemaakt? Sluit dan deze pagina.",
    confirmed_heading: "Uw adres is bevestigd",
    confirmed_body: "Ga terug naar Tinker en druk op Bevestigd!. U kunt deze pagina sluiten.",
    reset_done_heading: "Uw nieuwe wachtwoord is ingesteld",
    reset_done_body: "Ga terug naar Tinker en meld u ermee aan. U kunt deze pagina sluiten.",
    try_again: "U kunt deze pagina sluiten en het in Tinker opnieuw proberen.",
    sign_me_in: "Ja, aanmelden",
    code_not_mine: "Bent u niet net in Tinker begonnen met aanmelden, of is de code anders? Sluit dan deze pagina.",
    signed_in_heading: "U bent aangemeld",
    signed_in_body: "Ga terug naar Tinker. U kunt deze pagina sluiten.",
    ..NL
};

const PT: Words = Words {
    link_dead: "Esta ligação não funciona",
    verify_expired: "Expirou ou já foi usada. Inicie sessão de novo no Tinker para receber uma nova.",
    verify_resend: "Esta ligação expirou ou já foi usada. Carregue em Reenviar email no Tinker para receber uma nova.",
    verify_heading: "Confirmar o seu endereço de email?",
    verify_yes: "Sim, fui eu",
    verify_not_me: "Se não criou uma conta Tinker, feche esta página.",
    confirmed_heading: "O seu endereço está confirmado",
    confirmed_body: "Volte ao Tinker e carregue em Verificado!. Pode fechar esta página.",
    reset_heading: "Escolha uma nova palavra-passe",
    new_password: "Nova palavra-passe",
    repeat_password: "Repita a nova palavra-passe",
    set_password: "Guardar a nova palavra-passe",
    password_hint: "Pelo menos 10 caracteres. Todos os computadores com sessão iniciada nesta conta terão de a iniciar de novo com a nova palavra-passe.",
    reset_expired: "Expirou ou já foi usada. Carregue em Esqueceu-se da palavra-passe? no cartão de início de sessão do Tinker para receber uma nova.",
    passwords_differ: "As duas palavras-passe são diferentes.",
    too_short: "Use uma palavra-passe com pelo menos {n} caracteres.",
    too_long: "Use uma palavra-passe com {n} caracteres no máximo.",
    reset_done_heading: "A sua nova palavra-passe está guardada",
    reset_done_body: "Volte ao Tinker e inicie sessão com ela. Pode fechar esta página.",
    signin_failed: "O início de sessão falhou",
    callback_only: "Esta página só é aberta pelo início de sessão.",
    try_again: "Pode fechar esta página e tentar de novo no Tinker.",
    signin_heading: "Iniciar sessão no Tinker?",
    shows_code: "O Tinker mostra este código?",
    sign_me_in: "Sim, iniciar sessão",
    code_not_mine: "Se não acabou de iniciar sessão no Tinker, ou se o código é diferente, feche esta página.",
    signed_in_heading: "Tem a sessão iniciada",
    signed_in_body: "Volte ao Tinker. Pode fechar esta página.",
    signin_gone: "Este início de sessão é desconhecido, expirou ou já foi usado. Comece de novo no Tinker.",
};

const PT_INFORMAL: Words = Words {
    verify_expired: "Expirou ou já foi usada. Inicia sessão de novo no Tinker para receberes uma nova.",
    verify_resend: "Esta ligação expirou ou já foi usada. Carrega em Reenviar email no Tinker para receberes uma nova.",
    verify_heading: "Confirmar o teu endereço de email?",
    verify_not_me: "Se não criaste uma conta Tinker, fecha esta página.",
    confirmed_heading: "O teu endereço está confirmado",
    confirmed_body: "Volta ao Tinker e carrega em Verificado!. Podes fechar esta página.",
    reset_heading: "Escolhe uma nova palavra-passe",
    repeat_password: "Repete a nova palavra-passe",
    reset_expired: "Expirou ou já foi usada. Carrega em Esqueceste-te da palavra-passe? no cartão de início de sessão do Tinker para receberes uma nova.",
    too_short: "Usa uma palavra-passe com pelo menos {n} caracteres.",
    too_long: "Usa uma palavra-passe com {n} caracteres no máximo.",
    reset_done_heading: "A tua nova palavra-passe está guardada",
    reset_done_body: "Volta ao Tinker e inicia sessão com ela. Podes fechar esta página.",
    try_again: "Podes fechar esta página e tentar de novo no Tinker.",
    code_not_mine: "Se não acabaste de iniciar sessão no Tinker, ou se o código é diferente, fecha esta página.",
    signed_in_heading: "Tens a sessão iniciada",
    signed_in_body: "Volta ao Tinker. Podes fechar esta página.",
    signin_gone: "Este início de sessão é desconhecido, expirou ou já foi usado. Começa de novo no Tinker.",
    ..PT
};

const PT_BR: Words = Words {
    link_dead: "Este link não funciona",
    verify_expired: "Ele expirou ou já foi usado. Entre de novo no Tinker para receber um novo.",
    verify_resend: "Este link expirou ou já foi usado. Clique em Reenviar e-mail no Tinker para receber um novo.",
    verify_heading: "Confirmar seu endereço de e-mail?",
    verify_yes: "Sim, fui eu",
    verify_not_me: "Se você não criou uma conta do Tinker, feche esta página.",
    confirmed_heading: "Seu endereço está confirmado",
    confirmed_body: "Volte ao Tinker e clique em Verificado!. Você pode fechar esta página.",
    reset_heading: "Escolha uma nova senha",
    new_password: "Nova senha",
    repeat_password: "Repita a nova senha",
    set_password: "Salvar a nova senha",
    password_hint: "Pelo menos 10 caracteres. Todos os computadores conectados a esta conta terão de entrar de novo com a nova senha.",
    reset_expired: "Ele expirou ou já foi usado. Clique em Esqueceu a senha? no cartão de login do Tinker para receber um novo.",
    passwords_differ: "As duas senhas são diferentes.",
    too_short: "Use uma senha com pelo menos {n} caracteres.",
    too_long: "Use uma senha com no máximo {n} caracteres.",
    reset_done_heading: "Sua nova senha foi salva",
    reset_done_body: "Volte ao Tinker e entre com ela. Você pode fechar esta página.",
    signin_failed: "Não foi possível entrar",
    callback_only: "Esta página só é aberta pelo login.",
    try_again: "Você pode fechar esta página e tentar de novo no Tinker.",
    signin_heading: "Entrar no Tinker?",
    shows_code: "O Tinker mostra este código?",
    sign_me_in: "Sim, entrar",
    code_not_mine: "Se você não acabou de começar a entrar no Tinker, ou se o código é diferente, feche esta página.",
    signed_in_heading: "Você entrou",
    signed_in_body: "Volte ao Tinker. Você pode fechar esta página.",
    signin_gone: "Este login é desconhecido, expirou ou já foi usado. Comece de novo no Tinker.",
};

/// The words in `language`, one of `confirm_mail::LANGUAGES` (English for anything else).
pub fn words(language: &str) -> &'static Words {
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
        "pt-br" => &PT_BR,
        "pt-informal" => &PT_INFORMAL,
        _ => &EN,
    }
}

impl Words {
    /// A message of the server's own (it writes English) in these words, when it is one
    /// the pages show; anything else as it came.
    pub fn message(&self, english: &str) -> String {
        let number = |prefix: &str| {
            english
                .strip_prefix(prefix)
                .and_then(|rest| rest.strip_suffix(" characters."))
                .filter(|n| n.chars().all(|c| c.is_ascii_digit()))
                .map(str::to_string)
        };
        if let Some(n) = number("Use a password of at least ") {
            return self.too_short.replace("{n}", &n);
        }
        if let Some(n) = number("Use a password of at most ") {
            return self.too_long.replace("{n}", &n);
        }
        match english {
            "This link has expired or was already used. Press Resend email in Tinker to get a new one." => {
                self.verify_resend.into()
            }
            "this sign-in is unknown, expired or already used" => self.signin_gone.into(),
            _ => english.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_messages_on_the_pages_are_translated() {
        let de = words("de");
        assert_eq!(
            de.message("Use a password of at least 10 characters."),
            "Verwende ein Passwort mit mindestens 10 Zeichen."
        );
        assert_eq!(
            words("en").message("Use a password of at most 200 characters."),
            "Use a password of at most 200 characters."
        );
        assert_eq!(de.message("something else"), "something else");
        assert_eq!(words("fr-ca").shows_code, words("fr").shows_code);
        assert_ne!(words("de-formal").try_again, de.try_again);
        assert_eq!(words("ja").link_dead, EN.link_dead);
    }
}
