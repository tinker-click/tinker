//! `tinker-cli`: command line tools for a `tenkts-server`, run on the server.
//! Commands are `tinker-cli <thing> <action>`. The things so far:
//! - `errors`: the error reports kept in `tinker.sqlite` (the desktop app's and
//!   the server's own). Read only: it opens the database without write access, so
//!   it is safe beside a running server.
//! - `users`: list the accounts, block and unblock them, change a password,
//!   delete one with everything that is theirs.
//! - `model-logins`: the model logins the server hands to its people (provider,
//!   API key, model), and which one each person has.
//! - `clarifier-logins`: the prompt clarifier logins (TypeSafe's Jev) the server
//!   hands to its people, which one each person has, and the switch on each.
//! - `feedback`: what people think of the app, sent from its "Send feedback"
//!   dialog (read only).
//! - `audit`: the changes made with this tool (read only).
//! - `backups`: the copies of the database made before each change.
//!
//! Every command that changes the database first copies it into `backups/` in
//! the data folder (unless `--no-backup`), then makes the change through the
//! server's own code, then notes it in the `audit_log` table.
//!
//! Made for agents as well as people: output is JSON when it is not a terminal,
//! failures are JSON on stderr, the exit code says what went wrong, and
//! `--after-id` lets a caller ask only for what is new. Run `tinker-cli --help`.

use rusqlite::{params_from_iter, types::Value as Sql, Connection, OpenFlags};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::IsTerminal,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};
use tenkts_store::api::Platform;

const HELP: &str = "tinker-cli: command line tools for tenkts-server

USAGE
  tinker-cli <thing> <action> [options]

THINGS
  errors        the error reports from the desktop app and the server (read only)
  users         the accounts: list, add, block, unblock, verify, set-password, set-role, sign-out, delete
  model-logins  the model logins the server gives its users
  billing       prices, credit and what accounts spent on the model
  clarifier-logins  the prompt clarifier logins (TypeSafe's Jev) the server gives its users
  feedback      the stars and comments people send from the app (read only)
  audit         the changes made with tinker-cli (read only)
  backups       the copies of the database made before each change
  release       each app's newest version (desktop, iOS, Android), to ask older copies to update
  upload-limit  the largest file people may add to their files themselves
  default-role  the role people get when they make an account (the first one administers)
  invites       invite codes: a power-user account with model credit, for whoever signs up with one
  capabilities  what can be turned on and off for everyone: ratings, chat, verification
  mail          the SMTP server that sends email (confirmation links, Send by email)
  pages         the apps people published on the web: list, take-down
  handles       the names people publish under: list, delete (with all their pages)
  themes        the themes people made public: list, unpublish (make one private again)

CHANGES
  Every command that changes the database (users add, block, unblock, verify, set-password,
  set-role, sign-out, delete;
  model-logins add, edit, remove, set-default, assign; clarifier-logins add, edit,
  on, off, remove, set-default, assign; release set, clear;
  upload-limit set, clear; default-role set, clear; invites new, revoke, revoke-code;
  capabilities on, off; mail set, clear; pages take-down; handles delete;
  themes unpublish)
  first copies the database to
  <data>/backups/tinker-<time>-<action>.sqlite, safe while the server runs; the
  newest 20 are kept. Then it makes the change and notes it in the audit log,
  with who ran it ($SUDO_USER, else $USER) and the backup's name. The json of a
  change has \"backup\": <path>. --no-backup skips the copy. A change that fails
  removes its copy and leaves no audit entry.

tinker-cli pages
  tinker-cli pages [list] [--search <text>]      handle, page name, title, size, when (newest first)
  tinker-cli pages take-down <handle> [<name>]   take down one page, or all of a handle's pages

tinker-cli handles
  tinker-cli handles [list] [--search <text>]    handle, owner and the pages under it
  tinker-cli handles delete <handle>             delete the handle and every page under it

tinker-cli themes
  tinker-cli themes [list] [--search <text>]     the public themes: owner, id, name (by name)
  tinker-cli themes unpublish <email> <id>       make the owner's theme private again: it stays
                                                 theirs, out of everyone else's /theme (the
                                                 server may list it for up to a minute more)

tinker-cli users
  tinker-cli users [list] [--search <text>] [--blocked]
  tinker-cli users block <email>
  tinker-cli users unblock <email>
  tinker-cli users set-password <email> <new-password>
  tinker-cli users set-password <email> -        read the new password from stdin
  tinker-cli users add <email> <password>|- --name <name> [--role <role>]
  tinker-cli users set-role <email> <role>
  tinker-cli users sign-out <email>
  tinker-cli users verify <email>
  tinker-cli users delete <email>

  \"list\" shows every account, most recent sign-in first; --search matches the
  email or name, --blocked shows only blocked accounts.
  json: {\"total\", \"count\", \"users\": [{\"email\", \"name\", \"role\", \"blocked\",
         \"sign_in\": [\"password\", \"google\", ...], \"email_verified\", \"sessions\",
         \"apps\" (in their library, deleted ones left out), \"turns\" (requests that reached the agent),
         \"model_login\" (null: the default),
         \"clarifier_login\" (null: the default),
         \"clients\": [{\"app_version\", \"os\", \"seen\"}] (what the apps signed in say they are,
                     one per version and system, most recently used first; [] for apps
                     too old to say), \"created\", \"last_sign_in\" (null: never)}]}

  \"add\" makes an account that signs in with that email and password (10 to 200
  characters). To sign in, the address must also be on TENKTS_SERVER_ALLOW (the
  exact address, or *), as for anyone signing up with a password. --role is administrator,
  power-user, verified-user, user or guest (default: administrator for the first account, else user). It
  gets the default model login. \"-\" reads the password from stdin.
  json: {\"email\", \"created\": true, \"role\", \"backup\"}

  \"set-role\" gives the account a role; it applies from the person's next request.
  json: {\"email\", \"role\", \"backup\"}

  \"sign-out\" ends every session of the account: each computer signs in again.
  json: {\"email\", \"sessions_ended\": <n>, \"backup\"}

  \"verify\" vouches for the address of an account that registered with a password:
  until it is confirmed, by this or by the link mailed to it, it gets no model or
  clarifier login. Do this only when you know the address is theirs.
  json: {\"email\", \"email_verified\": true, \"backup\"}

  \"block\" stops a person signing in and ends their sessions at once; their
  library stays. \"unblock\" lets them back in.
  json: {\"email\", \"blocked\": true|false, \"sessions_ended\": <n>, \"backup\"}

  \"set-password\" changes the password of an account that signs in with a
  password (10 to 200 characters) and signs that person out everywhere. Accounts that sign in with
  Google or GitHub have no password and are refused. A password that starts with
  \"-\" goes after \"--\": tinker-cli users set-password <email> -- -secret-here
  A password on the command line is visible to others on the machine (ps) and
  stays in the shell history; use \"-\" with stdin for anything that matters.
  json: {\"email\", \"password_changed\": true, \"sessions_ended\": <n>, \"backup\"}

  \"delete\" removes the account and everything that is theirs, at once: their
  sign-ins and sessions, their whole library (apps, versions, files, prompts,
  settings, connectors), the ratings they gave and those of their apps. Their
  error reports stay, no longer linked to them. There is no undo but the backup.
  To keep their library, \"block\" them instead.
  json: {\"email\", \"deleted\": true, \"rows\": {<table>: <n>, ...}, \"backup\"}

tinker-cli model-logins
  tinker-cli model-logins list
  tinker-cli model-logins add <name> --provider <p> [--api-key <key>|-] [--base-url <url>] [--model <m>] [--context-window <tokens>|auto]
  tinker-cli model-logins edit <name> [--rename <new>] [--provider <p>] [--api-key <key>|-] [--base-url <url>] [--model <m>] [--context-window <tokens>|auto]
  tinker-cli model-logins remove <name>
  tinker-cli model-logins set-default <name>
  tinker-cli model-logins assign <email> <name>
  tinker-cli model-logins users
  tinker-cli model-logins providers
  tinker-cli model-logins models [<name>] [--provider <p>] [--api-key <key>|-] [--base-url <url>]

  A model login is the model provider the app uses and the credentials for it.
  The people on the server get theirs when they sign in; the app keeps it in
  memory only. The first one added is the default, and every new account gets
  the default. <p> is anthropic, openai, opencode-go, mistral, openrouter, local or a custom key.
  \"add\" with an existing name replaces that login. \"edit\" changes only what it
  is given and keeps the rest, the API key included (--model \"\" clears the model);
  --rename keeps its people on it. --context-window is how many tokens the
  model can read (200000, 200k, 1m); the app cuts long conversations to fit.
  \"add\" sets 1m unless told otherwise; \"auto\" uses the app's usual figure
  for the model. \"--api-key -\" reads the key
  from stdin (a key on the command line shows in ps and the shell history).
  \"remove\" moves its people to the default; the default cannot be removed.
  \"list\" shows the logins without their keys; \"users\" shows who has which.
  \"providers\" lists the providers the app knows, their usual address and the
  models to offer when a provider cannot list its own.
  \"models\" connects to a provider and lists the models it offers, as the app's
  /model does: those of the login <name>, or of --provider with --api-key and
  --base-url (the options also stand in for what the login has, to try a new key).
  It changes nothing. json: {\"provider\", \"base_url\", \"count\", \"models\": [{\"id\", \"name\"}]}

tinker-cli clarifier-logins
  tinker-cli clarifier-logins list
  tinker-cli clarifier-logins add <name> --api-key <key>|- [--model <m>] [--base-url <url>]
  tinker-cli clarifier-logins edit <name> [--rename <new>] [--api-key <key>|-] [--model <m>] [--base-url <url>]
  tinker-cli clarifier-logins on <name>
  tinker-cli clarifier-logins off <name>
  tinker-cli clarifier-logins remove <name>
  tinker-cli clarifier-logins set-default <name>
  tinker-cli clarifier-logins assign <email> <name>
  tinker-cli clarifier-logins users
  tinker-cli clarifier-logins models [<name>] [--api-key <key>|-] [--base-url <url>]
  tinker-cli clarifier-logins test <name>
  tinker-cli clarifier-logins usage [--days <n>]
  tinker-cli clarifier-logins limits
  tinker-cli clarifier-logins set-limit per-minute|per-day <n>|default

  The prompt clarifier is TypeSafe's Jev (https://typesafe.ai): before the
  prompt coach offers its questions for a short first request, the app asks Jev
  whether the request is too vague and what kind of app it means. A server can
  have several logins, each with its own TypeSafe account, and each person has
  one. People get theirs when they sign in or start the app, never see it, and
  use the coach's own rules whenever it is off, missing, slow or failing.
  The first one added is the default, and every new account gets the default.
  \"add\" with an existing name replaces that login's key, model and address; a
  new one starts on. \"edit\" changes only what it is given and keeps the rest, the
  key included; --rename keeps its people on it. --model defaults to jev-latest,
  --base-url to https://api.typesafe.ai. \"--api-key -\" reads the key from stdin.
  \"off\" stops handing it to the people on it but keeps it, and they get no other;
  \"on\" hands it out again (it needs a key). \"off\" and \"assign\" apply from the
  next call; \"on\" from each person's next start or sign-in. \"remove\" moves its
  people to the default; the default can be removed only as the last one, and
  its people then use the coach's rules.
  \"models\" lists the models the account may use, of the login <name> or with
  --api-key; it changes nothing. \"test\" says whether the key works and the
  login's model is among them; it changes nothing.
  The app's calls go through this server, which puts the login's key on them, so
  the key never reaches anyone's device. \"usage\" says how many calls each person
  made with each login over the last --days days (default and at most 90, today
  included), how many TypeSafe answered and its count of their input tokens.
  \"limits\" shows how many calls a person may make a minute and a day (UTC) before
  being told to wait; \"set-limit\" changes one at once (0: no limit; default: 120 a
  minute, 3000 a day).
  json: list {\"count\", \"clarifier_logins\": [{\"name\", \"enabled\", \"model\", \"base_url\", \"has_api_key\", \"default\"}]}
        (an empty model or base_url: the usual one)
        users {\"count\", \"users\": [{\"email\", \"clarifier_login\"}]}
        models {\"count\", \"models\": [{\"id\", \"name\"}]}
        test {\"ok\", \"model\", \"models\": [names]}
        usage {\"days\", \"count\", \"usage\": [{\"email\", \"login\", \"days\", \"calls\", \"answered\", \"input_tokens\"}]}
        limits {\"per_minute\", \"per_minute_set\", \"per_minute_usual\", \"per_day\",
                \"per_day_set\", \"per_day_usual\"} (_set: when it was set here, null for the usual)

tinker-cli feedback
  tinker-cli feedback [list] [--stars <n>[,<n>]] [--search <text>] [--user <id|email>] [--version <v>]
                             [--since <when>] [--until <when>] [--after-id N] [--limit N] [--oldest] [--full]
  tinker-cli feedback show <id>
  tinker-cli feedback summary [same filters]

  What people sent from the app's \"Send feedback\" dialog, newest first: 1 to 5
  stars (0: none picked) and what they wrote. --stars 1,2 shows the unhappy ones.
  The list cuts messages to 200 characters unless --full.
  json: list {\"total\", \"count\", \"feedback\": [{\"id\", \"time\", \"at\", \"stars\", \"message\",
               \"app_version\", \"os\", \"user_id\", \"user\" (email or null)}]}
        show  one of those
        summary {\"total\", \"last_24h\", \"rated\", \"average\", \"by_stars\": {\"1\"..\"5\"}, \"by_version\": [..]}

tinker-cli audit
  tinker-cli audit [list] [--action <a>] [--user <email>] [--search <text>]
                          [--since <when>] [--until <when>] [--after-id N] [--limit N] [--oldest]

  The changes made with tinker-cli, newest first. --action matches the action or
  its thing (users, users.block, model-logins.assign); --user the account changed.
  json: {\"total\", \"count\", \"entries\": [{\"id\", \"time\", \"at\", \"actor\", \"action\",
         \"target\", \"detail\" (the change's json), \"backup\" (file name or \"\")}]}

tinker-cli release
  tinker-cli release [show] [--platform desktop|ios|android]
  tinker-cli release set <version> [--platform desktop|ios|android] [--url <https page>]
                         [--minimum <version>] [--notes <text>]
  tinker-cli release clear [--platform desktop|ios|android]

  After publishing a new version of an app, \"release set\" tells the server;
  from their next start, older copies show a card asking to update (with a link
  to --url). No restart: the server reads it on every /v1/health. Each app has
  its own release: --platform is desktop (the default), ios or android, and
  for the phones --url is usually the app's App Store or Google Play page.
  --url and --minimum keep what was announced before for that app unless given
  (--minimum \"\" drops it); --notes, a line on what is new, is for this version
  only. Copies older than --minimum are told the update is required. \"clear\"
  stops the announcement (for the desktop, TENKTS_SERVER_LATEST_VERSION, if the
  server has it, applies again). \"show\" lists every app's, or --platform's.
  json: show {\"releases\": {\"desktop\", \"ios\", \"android\": {\"latest\", \"minimum\", \"url\",
              \"notes\", \"set\" (when)} or null},
              \"release\" and \"set\": the desktop's (or --platform's) as above}
        set  {\"platform\", \"latest\", \"minimum\", \"url\", \"notes\", \"backup\"}
        clear {\"platform\", \"cleared\", \"backup\"}

tinker-cli upload-limit
  tinker-cli upload-limit [show]
  tinker-cli upload-limit set <megabytes>      above 0, at most 25 (e.g. 10, 2.5)
  tinker-cli upload-limit clear

  The largest file a person may add to their files themselves (Add files in
  /files, or dropped on the app); what the model or an app makes is not limited.
  No restart: the server reads it on every upload and /v1/health. \"clear\"
  forgets it (TENKTS_SERVER_MAX_UPLOAD_MB, else 3 MB, applies again).
  json: show {\"max_upload\": bytes or null, \"set\" (when)}
        set  {\"max_upload\": bytes, \"backup\"}

tinker-cli billing
  tinker-cli billing prices
  tinker-cli billing set-price <model> [--login <name>] --input <usd> --output <usd> --cache-read <usd> --cache-write <usd>
  tinker-cli billing clear-price <model> [--login <name>]
  tinker-cli billing credit <email> <usd> [--notes <text>]   below zero takes credit away
  tinker-cli billing credit-all <usd> [--notes <text>]   adds it to every account's credit
  tinker-cli billing balance [--user <email>]
  tinker-cli billing usage [--user <email>] [--since 30d] [--until <when>]
  tinker-cli billing recent   the last 30 model calls through the server, newest first
  tinker-cli billing paddle   the Paddle settings, secrets by their last four characters
  tinker-cli billing paddle-set <setting> <value>|-   \"-\" reads it from stdin; \"\" clears it
  tinker-cli billing plans    the subscription plans on sale
  tinker-cli billing plan-set <key> <pri_...> <monthly-usd> [--name <text>] [--model-login <name>]
                              puts a plan on sale, or changes it; no --model-login: the default login
  tinker-cli billing plan-remove <key>   subscribers keep it until Paddle ends their subscription
  tinker-cli billing subscriptions [--user <email>]
  tinker-cli billing setup -  all of the above at once, from JSON on stdin (the TUI's S):
      {\"environment\", \"api_key\", \"webhook_secret\", \"client_token\", \"checkout_url\",
       \"packs\": [{\"key\", \"price_id\", \"credit\", \"name\"}],
       \"plans\": [{\"key\", \"price_id\", \"monthly_credit\", \"model_login\", \"name\"}]}
      a setting left out is kept (\"\" clears it); packs or plans given replace every
      one on sale; amounts are dollars; checked and saved together, or not at all
  tinker-cli billing packs    the credit packs on sale
  tinker-cli billing pack-set <key> <pri_...> <usd> [--name <text>]   puts a pack on sale, or changes it
  tinker-cli billing pack-remove <key>
  tinker-cli billing purchases [--user <email>]   newest first; open until Paddle says paid;
                              in-app purchases are kind store, their item the product id
  tinker-cli billing stores   the App Store and Google Play settings, secrets hidden, and what is missing
  tinker-cli billing apple-set <setting> <value>|-   issuer-id, key-id, private-key (the .p8),
                              bundle-id, environment (sandbox or production); \"-\" reads all of stdin
  tinker-cli billing google-set <setting> <value>|-   package-name, service-account (its JSON key),
                              notify-secret (the ?k= of the Pub/Sub push address)
  tinker-cli billing store-packs   the packs each store sells
  tinker-cli billing store-pack-set <apple|google> <product-id> <usd> [--name <text>]
                              the credit a store product gives, or a change of it
  tinker-cli billing store-pack-remove <apple|google> <product-id>

  What accounts spend on the model: everyone's calls go through the server,
  whatever their role, which charges each one to their prepaid credit at the
  price of the model they use. Providers people set up themselves are not
  counted. Prices are dollars per million tokens. A model without a price is
  free: its calls need no credit and are counted at $0. A call to a priced model
  without the credit for it is refused. With --login the price is that model
  login's alone, so people on different logins of the same model can pay
  different rates; a login without its own pays the model's. clear-price
  forgets one (a login's: it pays the model's again). estimated_calls ended before the
  provider gave its final count, so their tokens are partly an estimate. No
  restart: the server reads prices and credit on every call.

  Paddle takes the payments (docs/PAYMENTS-DESIGN.md). Its settings are
  environment (sandbox or live), api-key, webhook-secret (pdl_ntfset_..., from
  the notification destination), client-token (test_... in the sandbox) and
  checkout-url (the default payment link, e.g. https://store.tinker.click/pay).
  The api-key and webhook-secret are kept encrypted. Paddle sends its webhooks
  to <server>/v1/paddle/webhook. No restart: they are read on each use.

  The mobile apps buy credit in-app (docs/MOBILE-CREDIT-DESIGN.md). The server
  checks each purchase with Apple or Google and credits it once; a store sells
  when its settings are complete and it has a pack. The private-key,
  service-account and notify-secret are kept encrypted. Apple's notifications go
  to <server>/v1/apple/notifications (V2); Google's Pub/Sub push to
  <server>/v1/google/notifications?k=<notify-secret>.
  json: prices {\"prices\": [{\"model\", \"login\" (\"\" for the model's own), \"since\", \"input\", \"output\", \"cache_read\", \"cache_write\"}]}
        balance {\"balances\": [{\"email\", \"balance\"}]}
        paddle {\"settings\": [{\"setting\", \"value\", \"set_at\"}], \"ready\", \"problems\"}
        stores {\"apple\": {\"settings\": [...], \"packs\" (how many), \"ready\", \"problems\"}, \"google\": {...}}
        store-packs {\"packs\": [{\"store\", \"product_id\", \"name\", \"credit\"}]}
        recent {\"calls\": [{\"at\", \"email\", \"model\", \"prompt\", \"streamed_ms\",
                             \"complete\", \"charged\"}]}: every call through the server,
          charged or not, with the start of the person's last message; only the last 30
          are kept
        usage {\"usage\": [{\"email\", \"model\", \"calls\", \"estimated_calls\", \"input\", \"output\",
                            \"cache_read\", \"cache_write\", \"cost\"}], \"total_cost\"}
        (amounts are dollars as text, like \"$1.25\")

tinker-cli default-role
  tinker-cli default-role [show]
  tinker-cli default-role set <administrator|power-user|verified-user|user|guest>
  tinker-cli default-role clear

  The role an account gets when it is made: signing up with a password or with
  Google, GitHub or Apple, and \"users add\" without --role. The very first
  account on a server is always an administrator. Set here, it wins over
  TENKTS_SERVER_DEFAULT_ROLE; \"clear\" forgets it, and that (else user) applies
  again. No restart: the server reads it on each new account. Accounts already
  made keep their role (users set-role changes one).
  json: show {\"default_role\": role or null, \"set\" (when)}
        set  {\"default_role\": role, \"backup\"}

tinker-cli invites
  tinker-cli invites [list] [--user <email>]     every batch (or that account's): codes, used, expiry, credit
  tinker-cli invites show <batch id>             its codes (last four characters) and who used each
  tinker-cli invites new --name <name> [--count <n>] [--days <n>] [--credit <usd>] [--to <file>]
  tinker-cli invites new --user <email> [--name <name>] [...]
                                                 codes for that account to pass on to friends
  tinker-cli invites revoke <batch id>           its unused codes stop working
  tinker-cli invites revoke-code <code>          one code stops working

  Someone who creates an account with a code (on the app's create-your-account
  card, by password or with Google, GitHub or Apple) becomes a power user, gets
  the batch's model credit (--credit, default 100 USD), needs no confirmation
  email, and is let in whatever TENKTS_SERVER_ALLOW says, then and later. A code
  works once. Signing in to an account that already exists leaves it unused.
  \"new\" makes --count codes (default 10, at most 1000) that work for --days
  days (default 30) and prints them: this is the only time they are shown (the
  audit log notes the batch, not the codes). --to also writes them to a file,
  readable by its owner only, to hand out.
  json: list {\"batches\": [{\"id\", \"name\", \"created_by\", \"created\", \"expires\",
               \"credit\" (usd), \"codes\", \"used\", \"revoked\" (null: not)}]}
        show {\"batch\": {...}, \"codes\": [{\"ends\", \"used_by\", \"used\", \"revoked\"}]}
        new  {\"batch\": {...}, \"codes\": [\"K7QM-4XHT-9RWD\", ...], \"file\", \"backup\"}
        revoke {\"batch\", \"unused\": <n>, \"backup\"}; revoke-code {\"batch\", \"backup\"}

tinker-cli mail
  tinker-cli mail [show]
  tinker-cli mail set --host <host> [--security starttls|ssl|none] [--port <n>]
                      [--smtp-user <user> --password <password or ->]
                      --from \"Tinker <no-reply@example.com>\" [--daily-limit <n>]
  tinker-cli mail clear
  tinker-cli mail test <address>

  The SMTP server the server's email goes through: the links that confirm an
  address, and Send by email in the app. Set here, it wins over
  TENKTS_SERVER_SMTP_* and TENKTS_SERVER_MAIL_*; \"clear\" forgets it, and those
  apply again. No restart: the server reads it on each email.
  --security is starttls (the default), ssl, or none (only for a relay on this
  machine); --port defaults to 587, 465 or 25 to match. Give --smtp-user and
  --password together, or neither for a relay that needs no sign-in; leaving
  --password out keeps the one set before. \"-\" reads the password from stdin.
  The password is sealed like the keys of the model logins, and never shown.
  --daily-limit is the most emails one account may send in 24 hours (50).
  \"test\" reaches the SMTP server with what is set here and sends a message to
  <address> (what is set only in the server's environment is not visible here).
  json: show {\"mail\": {\"host\", \"port\", \"security\", \"user\", \"password_set\",
              \"from\", \"daily_limit\"} or null, \"set\" (when)}
        set  {\"host\", \"port\", \"security\", \"user\", \"from\", \"daily_limit\", \"backup\"}
        test {\"to\", \"sent\": true}

tinker-cli signin
  tinker-cli signin [show]
  tinker-cli signin set google|github --client-id <id> [--client-secret <secret or ->]
  tinker-cli signin set apple --client-id <services id> --team-id <id> --key-id <id>
                              [--key <file.p8 or ->]
  tinker-cli signin clear google|github|apple

  Sign-in with Google, GitHub and Apple. Set here, a provider wins over its
  TENKTS_SERVER_GOOGLE_*, _GITHUB_* or _APPLE_*; \"clear\" forgets it, and those
  apply again. No restart: the server reads them on each sign-in and /v1/health.
  Each provider sends the browser back to
  TENKTS_SERVER_PUBLIC_URL/v1/auth/callback/<provider>, so register that address
  with it; without TENKTS_SERVER_PUBLIC_URL one set here is not offered.
  The client secret (for Apple the .p8 key) is sealed like the keys of the model
  logins, and never shown; leaving it out keeps the one set before. \"-\" reads
  it from stdin (the whole of it, for --key).
  json: show {\"signin\": [{\"provider\", \"client_id\", \"team_id\", \"key_id\",
              \"secret_set\", \"set\" (when)} or {\"provider\", \"set\": null}]}
        set  {\"provider\", \"client_id\", \"backup\"}
        clear {\"provider\", \"cleared\", \"backup\"}

tinker-cli capabilities
  tinker-cli capabilities [list]
  tinker-cli capabilities on|off <ratings|chat|verification>

  What is turned on and off for everyone on this server. On unless turned off.
  ratings: stars and comments on public apps; the server refuses them when off.
  chat: Ask a question; the desktop app stops offering it when off, but the
  server cannot stop an app from asking the model itself, so iOS, Android and
  older desktop versions keep it.
  verification: accounts that registered with a password get no model or
  clarifier login until their address is confirmed (users verify, or the mailed
  link); off, they get theirs at once and no link is mailed.
  No restart: the server reads them on every request, and desktop apps follow
  when they next start. What people gave or asked before is kept.
  json: list {\"capabilities\": [{\"key\", \"label\", \"about\", \"on\", \"set\" (when, or null)}]}
        on, off {\"key\", \"on\", \"backup\"}

tinker-cli backups
  tinker-cli backups [list]
  tinker-cli backups create            a copy now, outside any change
  tinker-cli backups export [--to <path>|-]
                                       a copy to take away: /tmp/tinker-<time>.sqlite
                                       unless --to names a file or a folder;
                                       --to - writes it to stdout
  tinker-cli backups prune [--keep N]  keep only the newest N (default 20)

  \"export\" makes the same consistent copy outside the backups folder, so
  pruning never touches it and nothing deletes it: remove it when done. It is
  readable by its owner only (it holds the libraries, password hashes and the
  sealed API keys). Run through sudo -u tenkts, that is tenkts, so your own
  login (scp, FileZilla) cannot read it. To get a copy that is yours, let your
  shell make the file:
    sudo -u tenkts tinker-cli backups export --to - > /tmp/tinker.sqlite
  (--to - writes the copy to stdout and its json to stderr; run-tui-admin.sh
  does this for you). The export is noted in the audit log.
  json: export {\"export\": <path> or \"-\", \"bytes\"}

  To go back to a backup: stop tenkts-server, copy the file over
  <data>/tinker.sqlite (and delete tinker.sqlite-wal and tinker.sqlite-shm
  if present), start it again. A backup holds everything, libraries too, so
  it undoes every change made since, not just the one it was made for.
  json: list {\"dir\", \"count\", \"backups\": [{\"name\", \"path\", \"bytes\", \"time\", \"at\"}]}

tinker-cli errors
  tinker-cli errors [list]  [filters] [--limit N] [--oldest] [--after-id N]
  tinker-cli errors show <id>
  tinker-cli errors summary [filters]

  FILTERS (list and summary)
    --kind <k>[,<k>]     panic, ui, widget, llm, startup, server (comma = any of)
    --since <when>       24h, 90m, 7d, 2w, a date (2026-10-15) or a unix time
    --until <when>       same forms
    --search <text>      in the message, stack or context (case-insensitive)
    --version <v>        app version, e.g. 0.2.0
    --user <id|email>    only reports sent while that person was signed in
    --after-id <n>       only reports with an id above n (poll for new ones)

  OUTPUT
    --limit <n>          how many reports (default 50, 0 = all)
    --oldest             oldest first (default: newest first)
    --full               list: keep whole messages (default cuts them to 200 characters)

  OUTPUT SHAPE (json)
    list     {\"total\": <matching>, \"count\": <returned>, \"errors\": [report, ...]}
    show     report
    summary  {\"total\", \"last_24h\", \"first\", \"last\", \"by_kind\": [..], \"by_version\": [..], \"top\": [..]}
    report   {\"id\", \"time\" (unix seconds), \"at\" (ISO 8601 UTC), \"kind\", \"message\", \"context\",
              \"app_version\", \"os\", \"user_id\", \"user\" (email or null)}
             and, from `show` only, \"stack\"

OPTIONS FOR EVERY COMMAND
  --format json|jsonl|text   default: text on a terminal, json otherwise
  --json, --jsonl            same as --format json / jsonl
  --data <dir>               folder holding tinker.sqlite (default: $TENKTS_SERVER_DATA, else ./data)
  --no-backup                make a change without copying the database first
  --help                     this text

FAILURES
  {\"error\": \"...\"} on stderr. Exit codes: 0 ok, 1 failed, 2 bad usage, 3 no such item.

EXAMPLES
  tinker-cli users list --blocked
  tinker-cli users block ann@example.com
  tinker-cli audit --since 7d
  tinker-cli feedback --since 7d
  tinker-cli feedback --stars 1,2 --full
  tinker-cli backups
  tinker-cli errors summary --since 7d
  tinker-cli errors list --kind panic,server --since 24h --limit 20
  tinker-cli errors list --after-id 1250 --jsonl
  tinker-cli errors show 1312
";

enum Fail {
    Usage(String),
    Missing(String),
    Other(String),
}

impl From<rusqlite::Error> for Fail {
    fn from(e: rusqlite::Error) -> Self {
        Fail::Other(format!("database error: {e}"))
    }
}

fn main() -> ExitCode {
    let (message, code) = match run() {
        Ok(()) => return ExitCode::SUCCESS,
        Err(Fail::Usage(m)) => (m, 2),
        Err(Fail::Missing(m)) => (m, 3),
        Err(Fail::Other(m)) => (m, 1),
    };
    eprintln!("{}", json!({ "error": message }));
    ExitCode::from(code)
}

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Json,
    Jsonl,
    Text,
}

#[derive(Default)]
struct Args {
    thing: String,
    command: String,
    id: Option<i64>,
    /// Words after the action, for commands that take them (`users set-password`).
    words: Vec<String>,
    kinds: Vec<String>,
    /// `feedback --stars`: any of these.
    stars: Vec<i64>,
    since: Option<i64>,
    until: Option<i64>,
    search: Option<String>,
    version: Option<String>,
    user: Option<String>,
    after_id: Option<i64>,
    limit: Option<usize>,
    oldest: bool,
    full: bool,
    format: Option<Format>,
    data: Option<PathBuf>,
    provider: Option<String>,
    api_key: Option<String>,
    base_url: Option<String>,
    model: Option<String>,
    /// `model-logins --context-window`: tokens, 0 for the usual one for the model.
    context_window: Option<u64>,
    /// `model-logins edit --rename`.
    rename: Option<String>,
    /// `billing set-price`: dollars per million tokens.
    input: Option<String>,
    output: Option<String>,
    cache_read: Option<String>,
    cache_write: Option<String>,
    /// `billing set-price --login`, `clear-price --login`: the model login it is for.
    login: Option<String>,
    /// `release set --url`, `--minimum`, `--notes`, and `release --platform`.
    url: Option<String>,
    platform: Option<String>,
    minimum: Option<String>,
    notes: Option<String>,
    /// `billing plan-set --model-login`.
    model_login: Option<String>,
    blocked: bool,
    action: Option<String>,
    keep: Option<usize>,
    /// `backups export --to`.
    to: Option<PathBuf>,
    /// `users add --name`.
    name: Option<String>,
    /// `users add --role`.
    role: Option<String>,
    /// `invites new --count`, `--days`, `--credit` (dollars).
    count: Option<i64>,
    days: Option<i64>,
    credit: Option<String>,
    /// `mail set`: the SMTP server.
    host: Option<String>,
    port: Option<String>,
    security: Option<String>,
    smtp_user: Option<String>,
    password: Option<String>,
    from: Option<String>,
    daily_limit: Option<String>,
    /// `signin set`: the provider's app.
    client_id: Option<String>,
    client_secret: Option<String>,
    team_id: Option<String>,
    key_id: Option<String>,
    key: Option<String>,
    no_backup: bool,
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn number(what: &str, v: &str) -> Result<i64, Fail> {
    v.parse::<i64>()
        .map_err(|_| Fail::Usage(format!("{what} needs a number, not \"{v}\"")))
}

fn parse(argv: Vec<String>) -> Result<Args, Fail> {
    let mut a = Args::default();
    let mut it = argv.into_iter();
    let mut rest = false;
    while let Some(arg) = it.next() {
        // `--flag=value` as well as `--flag value`.
        let (flag, inline) = match arg.split_once('=') {
            Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())),
            _ => (arg.clone(), None),
        };
        // After `--`, and for a lone `-`, everything is a word, not an option.
        if rest || arg == "-" {
            a.words.push(arg);
            continue;
        }
        if arg == "--" {
            rest = true;
            continue;
        }
        let mut value = || {
            inline
                .clone()
                .or_else(|| it.next())
                .ok_or_else(|| Fail::Usage(format!("{flag} needs a value; see --help")))
        };
        match flag.as_str() {
            "-h" | "--help" => a.command = "help".into(),
            "--kind" => a.kinds.extend(
                value()?
                    .split(',')
                    .map(|k| k.trim().to_lowercase())
                    .filter(|k| !k.is_empty()),
            ),
            "--stars" => {
                for n in value()?.split(',').map(str::trim).filter(|n| !n.is_empty()) {
                    let n = number(&flag, n)?;
                    if !(0..=5).contains(&n) {
                        return Err(Fail::Usage(format!("{flag} is 0 to 5, not {n}")));
                    }
                    a.stars.push(n);
                }
            }
            "--since" => a.since = Some(when(&flag, &value()?)?),
            "--until" => a.until = Some(when(&flag, &value()?)?),
            "--search" => a.search = Some(value()?),
            "--version" => a.version = Some(value()?),
            "--user" => a.user = Some(value()?),
            "--after-id" => a.after_id = Some(number(&flag, &value()?)?),
            "--limit" => a.limit = Some(number(&flag, &value()?)?.max(0) as usize),
            "--oldest" => a.oldest = true,
            "--full" => a.full = true,
            "--json" => a.format = Some(Format::Json),
            "--jsonl" => a.format = Some(Format::Jsonl),
            "--format" => {
                a.format = Some(match value()?.as_str() {
                    "json" => Format::Json,
                    "jsonl" => Format::Jsonl,
                    "text" => Format::Text,
                    other => {
                        return Err(Fail::Usage(format!(
                            "--format is json, jsonl or text, not \"{other}\""
                        )))
                    }
                })
            }
            "--data" => a.data = Some(PathBuf::from(value()?)),
            "--provider" => a.provider = Some(value()?),
            "--api-key" => a.api_key = Some(value()?),
            "--base-url" => a.base_url = Some(value()?),
            "--model" => a.model = Some(value()?),
            "--context-window" => {
                a.context_window = Some(parse_window(&value()?)?);
            }
            "--rename" => a.rename = Some(value()?),
            "--input" => a.input = Some(value()?),
            "--output" => a.output = Some(value()?),
            "--cache-read" => a.cache_read = Some(value()?),
            "--cache-write" => a.cache_write = Some(value()?),
            "--login" => a.login = Some(value()?),
            "--url" => a.url = Some(value()?),
            "--minimum" => a.minimum = Some(value()?),
            "--notes" => a.notes = Some(value()?),
            "--model-login" => a.model_login = Some(value()?),
            "--platform" => a.platform = Some(value()?),
            "--blocked" => a.blocked = true,
            "--action" => a.action = Some(value()?),
            "--keep" => a.keep = Some(number(&flag, &value()?)?.max(0) as usize),
            "--to" => a.to = Some(PathBuf::from(value()?)),
            "--name" => a.name = Some(value()?),
            "--role" => a.role = Some(value()?),
            "--count" => a.count = Some(number(&flag, &value()?)?),
            "--days" => a.days = Some(number(&flag, &value()?)?),
            "--credit" => a.credit = Some(value()?),
            "--host" => a.host = Some(value()?),
            "--port" => a.port = Some(value()?),
            "--security" => a.security = Some(value()?),
            "--smtp-user" => a.smtp_user = Some(value()?),
            "--password" => a.password = Some(value()?),
            "--from" => a.from = Some(value()?),
            "--daily-limit" => a.daily_limit = Some(value()?),
            "--client-id" => a.client_id = Some(value()?),
            "--client-secret" => a.client_secret = Some(value()?),
            "--team-id" => a.team_id = Some(value()?),
            "--key-id" => a.key_id = Some(value()?),
            "--key" => a.key = Some(value()?),
            "--no-backup" => a.no_backup = true,
            // An amount below zero, not an option.
            w if a.thing == "billing"
                && a.command == "credit"
                && a.words.len() == 1
                && tenkts_server::auth::metering::parse_usd(w).is_some() =>
            {
                a.words.push(w.into())
            }
            f if f.starts_with('-') => {
                return Err(Fail::Usage(format!("unknown option {f}; see --help")))
            }
            "help" if a.thing.is_empty() => a.command = "help".into(),
            w if a.thing.is_empty() => {
                if !matches!(
                    w,
                    "errors"
                        | "users"
                        | "model-logins"
                        | "billing"
                        | "clarifier-logins"
                        | "feedback"
                        | "audit"
                        | "backups"
                        | "release"
                        | "upload-limit"
                        | "default-role"
                        | "invites"
                        | "capabilities"
                        | "mail"
                        | "signin"
                        | "pages"
                        | "handles"
                        | "themes"
                ) {
                    return Err(Fail::Usage(format!(
                        "unknown thing \"{w}\"; the things are: errors, users, model-logins, billing, clarifier-logins, feedback, audit, backups, release, upload-limit, default-role, invites, capabilities, mail, signin, pages, handles, themes (see --help)"
                    )));
                }
                a.thing = w.into()
            }
            w if a.command.is_empty()
                && match a.thing.as_str() {
                    "errors" | "feedback" => matches!(w, "list" | "show" | "summary"),
                    "users" => matches!(
                        w,
                        "list"
                            | "add"
                            | "block"
                            | "unblock"
                            | "verify"
                            | "set-password"
                            | "set-role"
                            | "sign-out"
                            | "delete"
                    ),
                    "audit" => w == "list",
                    "billing" => matches!(
                        w,
                        "prices"
                            | "set-price"
                            | "clear-price"
                            | "credit"
                            | "credit-all"
                            | "balance"
                            | "usage"
                            | "recent"
                            | "paddle"
                            | "paddle-set"
                            | "packs"
                            | "pack-set"
                            | "pack-remove"
                            | "purchases"
                            | "plans"
                            | "plan-set"
                            | "plan-remove"
                            | "subscriptions"
                            | "setup"
                            | "stores"
                            | "apple-set"
                            | "google-set"
                            | "store-packs"
                            | "store-pack-set"
                            | "store-pack-remove"
                    ),
                    "backups" => matches!(w, "list" | "create" | "prune" | "export"),
                    "release" | "upload-limit" | "default-role" => {
                        matches!(w, "show" | "set" | "clear")
                    }
                    "capabilities" => matches!(w, "list" | "on" | "off"),
                    "mail" => matches!(w, "show" | "set" | "clear" | "test"),
                    "signin" => matches!(w, "show" | "set" | "clear"),
                    "clarifier-logins" => matches!(
                        w,
                        "list"
                            | "add"
                            | "edit"
                            | "on"
                            | "off"
                            | "remove"
                            | "set-default"
                            | "assign"
                            | "users"
                            | "models"
                            | "test"
                            | "usage"
                            | "limits"
                            | "set-limit"
                    ),
                    "pages" => matches!(w, "list" | "take-down"),
                    "handles" => matches!(w, "list" | "delete"),
                    "themes" => matches!(w, "list" | "unpublish"),
                    "invites" => matches!(w, "list" | "show" | "new" | "revoke" | "revoke-code"),
                    _ => false,
                } =>
            {
                a.command = w.into()
            }
            w if a.thing == "model-logins"
                && a.command.is_empty()
                && matches!(
                    w,
                    "list"
                        | "add"
                        | "edit"
                        | "remove"
                        | "set-default"
                        | "assign"
                        | "users"
                        | "providers"
                        | "models"
                ) =>
            {
                a.command = w.into()
            }
            w if matches!(a.thing.as_str(), "model-logins" | "clarifier-logins")
                && !a.command.is_empty() =>
            {
                a.words.push(w.into())
            }
            w if a.thing == "billing"
                && matches!(
                    a.command.as_str(),
                    "set-price"
                        | "clear-price"
                        | "credit"
                        | "credit-all"
                        | "paddle-set"
                        | "pack-set"
                        | "pack-remove"
                        | "plan-set"
                        | "plan-remove"
                        | "setup"
                        | "apple-set"
                        | "google-set"
                        | "store-pack-set"
                        | "store-pack-remove"
                ) =>
            {
                a.words.push(w.into())
            }
            w if a.thing == "users"
                && matches!(
                    a.command.as_str(),
                    "add"
                        | "block"
                        | "unblock"
                        | "verify"
                        | "set-password"
                        | "set-role"
                        | "sign-out"
                        | "delete"
                ) =>
            {
                a.words.push(w.into())
            }
            w if matches!(
                a.thing.as_str(),
                "release" | "upload-limit" | "default-role"
            ) && a.command == "set" =>
            {
                a.words.push(w.into())
            }
            w if a.thing == "capabilities" && matches!(a.command.as_str(), "on" | "off") => {
                a.words.push(w.into())
            }
            w if a.thing == "mail" && a.command == "test" => a.words.push(w.into()),
            w if a.thing == "signin" && matches!(a.command.as_str(), "set" | "clear") => {
                a.words.push(w.into())
            }
            w if a.thing == "pages" && a.command == "take-down" => a.words.push(w.into()),
            w if a.thing == "handles" && a.command == "delete" => a.words.push(w.into()),
            w if a.thing == "themes" && a.command == "unpublish" => a.words.push(w.into()),
            w if a.thing == "invites" && matches!(a.command.as_str(), "revoke" | "revoke-code") => {
                a.words.push(w.into())
            }
            w if a.command == "show" && a.id.is_none() => {
                a.id = Some(number("the id", w.trim_start_matches('#'))?)
            }
            w => return Err(Fail::Usage(format!("unexpected \"{w}\"; see --help"))),
        }
    }
    if a.command.is_empty() {
        // `tinker-cli` alone is a question; `tinker-cli <thing>` lists.
        a.command = match a.thing.as_str() {
            "" => "help",
            "release" | "upload-limit" | "default-role" | "mail" | "signin" => "show",
            "billing" => "usage",
            _ => "list",
        }
        .into();
    }
    Ok(a)
}

/// `24h`, `90m`, `7d`, `2w`, `2026-10-15`, or a unix time, as unix seconds.
fn when(flag: &str, text: &str) -> Result<i64, Fail> {
    let t = text.trim();
    for (unit, secs) in [("m", 60), ("h", 3600), ("d", 86400), ("w", 604800)] {
        if let Some(n) = t.strip_suffix(unit).and_then(|n| n.parse::<i64>().ok()) {
            return Ok(now() - n * secs);
        }
    }
    if let Ok(n) = t.parse::<i64>() {
        return Ok(n);
    }
    let p: Vec<i64> = t.split('-').filter_map(|x| x.parse().ok()).collect();
    match p[..] {
        [y, m, d] if (1..=12).contains(&m) && (1..=31).contains(&d) => {
            Ok(days_from_civil(y, m, d) * 86400)
        }
        _ => Err(Fail::Usage(format!(
            "{flag} is like 24h, 7d, 2026-10-15 or a unix time, not \"{text}\""
        ))),
    }
}

// Days since 1970-01-01 and back (Howard Hinnant's civil calendar algorithms).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn iso(t: i64) -> String {
    tenkts_server::auth::invites::iso(t)
}

/// The server's database (accounts, error reports and libraries), which must exist already.
fn accounts_file(a: &Args) -> Result<PathBuf, Fail> {
    let dir = a
        .data
        .clone()
        .or_else(|| std::env::var_os("TENKTS_SERVER_DATA").map(PathBuf::from))
        .unwrap_or_else(|| "data".into());
    let file = dir.join(tenkts_server::DATABASE_FILE);
    if !file.exists() {
        return Err(Fail::Other(format!(
            "{} not found; use --data <folder> or set TENKTS_SERVER_DATA",
            file.display()
        )));
    }
    Ok(file)
}

/// The server's own account code on the database.
fn open_auth(file: &Path) -> Result<tenkts_server::Auth, Fail> {
    tenkts_server::Auth::open(file, vec![], "", tenkts_server::Allow::default())
        .map_err(|e| Fail::Other(format!("cannot open {}: {e}", file.display())))
}

// ------------------------------------------------------------ changes

/// Backups kept in `<data>/backups`; a new one drops the oldest past this.
const KEEP_BACKUPS: usize = 20;

/// Who makes a change, for the audit log: the person behind sudo, else the
/// account running this.
fn actor() -> String {
    ["SUDO_USER", "USER", "USERNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| "unknown".into())
}

fn backups_dir(file: &Path) -> PathBuf {
    file.with_file_name("backups")
}

#[cfg(unix)]
fn private(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn private(_: &Path, _: u32) {}

/// Copy the database to `backups/tinker-<time>-<why>.sqlite`. `VACUUM INTO`
/// makes a consistent copy while the server runs. Then only the newest
/// `KEEP_BACKUPS` stay.
fn make_backup(file: &Path, why: &str) -> Result<PathBuf, Fail> {
    let dir = backups_dir(file);
    std::fs::create_dir_all(&dir)
        .map_err(|e| Fail::Other(format!("cannot make {}: {e}", dir.display())))?;
    // A backup holds everything the database does: for the owner only.
    private(&dir, 0o700);
    let stamp: String = iso(now())
        .chars()
        .filter(|c| !matches!(c, '-' | ':'))
        .collect();
    let mut dest = dir.join(format!("tinker-{stamp}-{why}.sqlite"));
    let mut n = 1;
    while dest.exists() {
        n += 1;
        dest = dir.join(format!("tinker-{stamp}-{why}-{n}.sqlite"));
    }
    copy_database(file, &dest)?;
    prune(&dir, KEEP_BACKUPS)?;
    Ok(dest)
}

/// A consistent copy of the database at `dest` (a new file), safe while the
/// server runs (`VACUUM INTO`), readable by its owner only.
fn copy_database(file: &Path, dest: &Path) -> Result<(), Fail> {
    if dest.exists() {
        return Err(Fail::Other(format!("{} is there already", dest.display())));
    }
    let db = Connection::open_with_flags(
        file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| Fail::Other(format!("cannot open {}: {e}", file.display())))?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    db.execute("VACUUM INTO ?1", [dest.to_string_lossy()])
        .map_err(|e| {
            Fail::Other(format!(
                "cannot copy the database to {}: {e}",
                dest.display()
            ))
        })?;
    // It holds everything the database does: for the owner only.
    private(dest, 0o600);
    Ok(())
}

/// The backups, oldest first: `(name, path, bytes, modified as unix seconds)`.
/// The names start with the time, so they sort in order.
fn backup_files(dir: &Path) -> Vec<(String, PathBuf, u64, i64)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut list: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !(name.starts_with("tinker-") && name.ends_with(".sqlite")) {
                return None;
            }
            let meta = e.metadata().ok()?;
            let time = meta
                .modified()
                .ok()?
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_secs();
            Some((name, e.path(), meta.len(), time as i64))
        })
        .collect();
    list.sort_by(|a, b| a.0.cmp(&b.0));
    list
}

/// Delete all but the newest `keep` backups; returns how many went.
fn prune(dir: &Path, keep: usize) -> Result<usize, Fail> {
    let list = backup_files(dir);
    let extra = list.len().saturating_sub(keep);
    for (_, path, ..) in &list[..extra] {
        std::fs::remove_file(path)
            .map_err(|e| Fail::Other(format!("cannot delete {}: {e}", path.display())))?;
    }
    Ok(extra)
}

/// A change to the database: a copy of it first (unless --no-backup), then the
/// change through the server's own code (`make` returns its json and its text),
/// then a line in the audit log. A change that fails takes its copy away again.
fn change(
    a: &Args,
    format: Format,
    action: &str,
    target: &str,
    make: impl FnOnce(&tenkts_server::Auth) -> Result<(Value, String), Fail>,
) -> Result<(), Fail> {
    change_hiding(a, format, action, target, &[], make)
}

/// `change`, whose json has secrets under `hidden` (the codes of a new invite batch):
/// printed, but left out of the audit log.
fn change_hiding(
    a: &Args,
    format: Format,
    action: &str,
    target: &str,
    hidden: &[&str],
    make: impl FnOnce(&tenkts_server::Auth) -> Result<(Value, String), Fail>,
) -> Result<(), Fail> {
    let file = accounts_file(a)?;
    let backup = if a.no_backup {
        None
    } else {
        Some(make_backup(&file, action)?)
    };
    let made = open_auth(&file).and_then(|auth| make(&auth).map(|done| (auth, done)));
    let (auth, (mut what, text)) = match made {
        Ok(done) => done,
        Err(e) => {
            if let Some(b) = &backup {
                let _ = std::fs::remove_file(b);
            }
            return Err(e);
        }
    };
    let name = backup
        .as_ref()
        .and_then(|b| b.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut noted = what.clone();
    if let Some(o) = noted.as_object_mut() {
        for k in hidden {
            o.remove(*k);
        }
    }
    if let Err(e) = auth.record_audit(&actor(), action, target, &noted.to_string(), &name) {
        // The change is made, so this is no failure; but say the log missed it.
        eprintln!(
            "{}",
            json!({ "warning": format!("the change is made but the audit log missed it: {e}") })
        );
    }
    what["backup"] = backup.as_ref().map(|b| b.display().to_string()).into();
    match format {
        Format::Json | Format::Jsonl => println!("{what}"),
        Format::Text => {
            println!("{text}");
            if let Some(b) = &backup {
                println!("backup: {}", b.display());
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------ users

fn set_password(a: &Args, format: Format) -> Result<(), Fail> {
    let (email, password) = match &a.words[..] {
        [email, password] => (email, password_word(password)?),
        _ => {
            return Err(Fail::Usage(
                "usage: tinker-cli users set-password <email> <new-password>".into(),
            ))
        }
    };
    let email = email.trim().to_lowercase();
    change(a, format, "users.set-password", &email, |auth| {
        // The server's own code, so the password is checked and hashed exactly as at sign-up.
        let ended = auth.set_password(&email, &password).map_err(|e| {
            if e.starts_with("no account") {
                Fail::Missing(e)
            } else if e.starts_with("use a password") {
                Fail::Usage(e)
            } else {
                Fail::Other(e)
            }
        })?;
        Ok((
            json!({ "email": email, "password_changed": true, "sessions_ended": ended }),
            format!("password changed for {email}; {ended} sessions ended"),
        ))
    })
}

/// `users block` and `users unblock`. Blocking ends the person's sessions; their
/// library stays.
fn block(a: &Args, format: Format) -> Result<(), Fail> {
    let [email] = &a.words[..] else {
        return Err(Fail::Usage(format!(
            "usage: tinker-cli users {} <email>",
            a.command
        )));
    };
    let email = email.trim().to_lowercase();
    let blocked = a.command == "block";
    change(a, format, &format!("users.{}", a.command), &email, |auth| {
        let ended = auth.set_disabled(&email, blocked).map_err(|e| {
            if e.starts_with("no account") {
                Fail::Missing(e)
            } else {
                Fail::Other(e)
            }
        })?;
        Ok((
            json!({ "email": email, "blocked": blocked, "sessions_ended": ended }),
            if blocked {
                format!("{email} blocked; {ended} sessions ended")
            } else {
                format!("{email} unblocked")
            },
        ))
    })
}

/// `users verify`: the administrator vouches for the address of a password account.
fn verify(a: &Args, format: Format) -> Result<(), Fail> {
    let [email] = &a.words[..] else {
        return Err(Fail::Usage("usage: tinker-cli users verify <email>".into()));
    };
    let email = email.trim().to_lowercase();
    change(a, format, "users.verify", &email, |auth| {
        auth.set_email_verified(&email).map_err(|e| {
            if e.starts_with("no account") {
                Fail::Missing(e)
            } else {
                Fail::Other(e)
            }
        })?;
        Ok((
            json!({ "email": email, "email_verified": true }),
            format!("{email} is verified; it gets its model login when they press Verified! in the app, or it starts again"),
        ))
    })
}

/// `users delete`: the account and everything that is theirs (see `Auth::delete_user`).
fn delete_user(a: &Args, format: Format) -> Result<(), Fail> {
    let [email] = &a.words[..] else {
        return Err(Fail::Usage("usage: tinker-cli users delete <email>".into()));
    };
    let email = email.trim().to_lowercase();
    change(a, format, "users.delete", &email, |auth| {
        let gone = auth.delete_user(&email).map_err(|e| {
            if e.starts_with("no account") {
                Fail::Missing(e)
            } else {
                Fail::Other(e)
            }
        })?;
        let rows: serde_json::Map<String, Value> =
            gone.iter().map(|(t, n)| (t.clone(), json!(n))).collect();
        let list: Vec<String> = gone.iter().map(|(t, n)| format!("{t} {n}")).collect();
        Ok((
            json!({ "email": email, "deleted": true, "rows": rows }),
            format!("{email} deleted; rows removed: {}", list.join(", ")),
        ))
    })
}

/// A password from the words (`-` reads a line from stdin).
fn password_word(word: &str) -> Result<String, Fail> {
    if word != "-" {
        return Ok(word.to_string());
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|e| Fail::Other(format!("cannot read the password: {e}")))?;
    // Only the line break is dropped; spaces may be part of a password.
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn parse_role(text: &str) -> Result<tenkts_store::api::Role, Fail> {
    tenkts_store::api::Role::from_key(text).ok_or_else(|| {
        Fail::Usage(format!(
            "the roles are administrator, power-user, verified-user, user and guest, not \"{text}\""
        ))
    })
}

/// `users add`: a password account, made by the administrator.
fn add_user(a: &Args, format: Format) -> Result<(), Fail> {
    let [email, password] = &a.words[..] else {
        return Err(Fail::Usage(
            "usage: tinker-cli users add <email> <password>|- --name <name> [--role <role>]"
                .into(),
        ));
    };
    let password = password_word(password)?;
    let role = a.role.as_deref().map(parse_role).transpose()?;
    let email = email.trim().to_lowercase();
    let name = a.name.clone().unwrap_or_default();
    change(a, format, "users.add", &email, |auth| {
        let role = auth
            .create_user(&email, &name, &password, role)
            .map_err(|e| {
                if e.starts_with("use a password")
                    || e.contains("not an email")
                    || e == tenkts_server::NEEDS_NAME
                {
                    Fail::Usage(e)
                } else {
                    Fail::Other(e)
                }
            })?;
        Ok((
            json!({ "email": email, "created": true, "role": role.key() }),
            format!("{email} added as {}", role.key()),
        ))
    })
}

/// `users set-role`.
fn set_role(a: &Args, format: Format) -> Result<(), Fail> {
    let [email, role] = &a.words[..] else {
        return Err(Fail::Usage(
            "usage: tinker-cli users set-role <email> <role>".into(),
        ));
    };
    let role = parse_role(role)?;
    let email = email.trim().to_lowercase();
    change(a, format, "users.set-role", &email, |auth| {
        auth.set_role(&email, role).map_err(|e| {
            if e.starts_with("no account") {
                Fail::Missing(e)
            } else {
                Fail::Other(e)
            }
        })?;
        Ok((
            json!({ "email": email, "role": role.key() }),
            format!("{email} is now {}", role.key()),
        ))
    })
}

/// `users sign-out`: end every session of the account.
fn sign_out(a: &Args, format: Format) -> Result<(), Fail> {
    let [email] = &a.words[..] else {
        return Err(Fail::Usage(
            "usage: tinker-cli users sign-out <email>".into(),
        ));
    };
    let email = email.trim().to_lowercase();
    change(a, format, "users.sign-out", &email, |auth| {
        let ended = auth.end_sessions(&email).map_err(|e| {
            if e.starts_with("no account") {
                Fail::Missing(e)
            } else {
                Fail::Other(e)
            }
        })?;
        Ok((
            json!({ "email": email, "sessions_ended": ended }),
            format!("{email} signed out; {ended} sessions ended"),
        ))
    })
}

fn users_list(a: &Args, format: Format) -> Result<(), Fail> {
    let db = read_only(a)?;
    let mut sql = vec!["1=1".to_string()];
    let mut vals = Vec::<Sql>::new();
    if a.blocked {
        sql.push("u.disabled = 1".into());
    }
    if let Some(s) = &a.search {
        sql.push("(u.email LIKE ? ESCAPE '\\' OR u.name LIKE ? ESCAPE '\\')".into());
        vals.extend((0..2).map(|_| Sql::Text(like(s))));
    }
    let clause = sql.join(" AND ");
    let total: i64 = db.query_row(
        &format!("SELECT COUNT(*) FROM users u WHERE {clause}"),
        params_from_iter(vals.iter()),
        |r| r.get(0),
    )?;
    // A server that has not started since there were clarifier logins: none yet.
    let clarifier_login = if has_table(&db, "clarifier_logins")? {
        "(SELECT name FROM clarifier_logins WHERE id = u.clarifier_login_id)"
    } else {
        "NULL"
    };
    // A server that has not started since addresses were confirmed: all of them count.
    let has_verified: bool = db.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('users') WHERE name = 'email_verified'",
        [],
        |r| r.get(0),
    )?;
    let email_verified = if has_verified {
        "u.email_verified"
    } else {
        "1"
    };
    // A database the server has not opened yet has no library tables: nothing made.
    let apps = if has_table(&db, "apps")? {
        "(SELECT COUNT(*) FROM apps WHERE owner = u.id AND deleted_at IS NULL)"
    } else {
        "0"
    };
    let turns = if has_table(&db, "turns")? {
        "(SELECT COUNT(*) FROM turns WHERE owner = u.id)"
    } else {
        "0"
    };
    // A server that has not started since sessions noted the app: none known.
    let has_client: bool = db.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('sessions') WHERE name = 'app_version'",
        [],
        |r| r.get(0),
    )?;
    // Each version and system once, most recently used first: version, os and seen joined by char(31), each one by char(30).
    let clients = if has_client {
        format!(
            "(SELECT group_concat(app_version || char(31) || os || char(31) || seen, char(30))
              FROM (SELECT app_version, os, MAX(seen_at) AS seen FROM sessions
                    WHERE user_id = u.id AND expires_at > {} AND (app_version <> '' OR os <> '')
                    GROUP BY app_version, os ORDER BY seen DESC))",
            now()
        )
    } else {
        "NULL".to_string()
    };
    let mut sql = format!(
        "SELECT u.email, u.name, u.role, u.disabled, u.password_hash IS NOT NULL,
                (SELECT group_concat(provider, ',') FROM identities WHERE user_id = u.id),
                (SELECT COUNT(*) FROM sessions WHERE user_id = u.id AND expires_at > {}),
                u.created_at, u.last_login,
                (SELECT name FROM model_logins WHERE id = u.model_login_id),
                u.last_seen,
                {clarifier_login},
                {email_verified},
                {apps},
                {turns},
                {clients}
         FROM users u WHERE {clause} ORDER BY u.last_login DESC, u.email",
        now()
    );
    if let Some(n) = a.limit.filter(|n| *n > 0) {
        sql += &format!(" LIMIT {n}");
    }
    let users: Vec<Value> = db
        .prepare(&sql)?
        .query_map(params_from_iter(vals.iter()), |r| {
            let mut sign_in: Vec<String> = Vec::new();
            if r.get::<_, bool>(4)? {
                sign_in.push("password".into());
            }
            if let Some(p) = r.get::<_, Option<String>>(5)? {
                sign_in.extend(p.split(',').map(String::from));
            }
            let clients: Vec<Value> = r
                .get::<_, Option<String>>(15)?
                .unwrap_or_default()
                .split('\x1e')
                .filter(|c| !c.is_empty())
                .map(|c| {
                    let mut part = c.split('\x1f');
                    let (version, os) = (part.next().unwrap_or(""), part.next().unwrap_or(""));
                    let seen = part.next().and_then(|t| t.parse::<i64>().ok()).unwrap_or(0);
                    json!({
                        "app_version": version,
                        "os": os,
                        "seen": Some(seen).filter(|t| *t > 0).map(iso),
                    })
                })
                .collect();
            Ok(json!({
                "email": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "role": tenkts_server::auth::role_of(&r.get::<_, String>(2)?).key(),
                "blocked": r.get::<_, bool>(3)?,
                "sign_in": sign_in,
                "email_verified": r.get::<_, bool>(12)?,
                "sessions": r.get::<_, i64>(6)?,
                "apps": r.get::<_, i64>(13)?,
                "turns": r.get::<_, i64>(14)?,
                "model_login": r.get::<_, Option<String>>(9)?,
                "clarifier_login": r.get::<_, Option<String>>(11)?,
                "clients": clients,
                "created": iso(r.get(7)?),
                // 0: an account made with `users add` that has not signed in yet.
                "last_sign_in": Some(r.get::<_, i64>(8)?).filter(|t| *t > 0).map(iso),
                "last_seen": Some(r.get::<_, i64>(10)?).filter(|t| *t > 0).map(iso),
                // Seconds since their last request, so a reader needs no clock.
                "idle_secs": Some(r.get::<_, i64>(10)?).filter(|t| *t > 0).map(|t| (now() - t).max(0)),
            }))
        })?
        .collect::<Result<_, _>>()?;
    match format {
        Format::Json => println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({ "total": total, "count": users.len(), "users": users })
            )
            .unwrap()
        ),
        Format::Jsonl => users.iter().for_each(|u| println!("{u}")),
        Format::Text => {
            for u in &users {
                let s = |k: &str| u[k].as_str().unwrap_or("").to_string();
                let ways: Vec<&str> = u["sign_in"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .collect();
                println!(
                    "{:<32} {:<20} {:<13} {:<10} {:<16} {} sessions  {} apps  {} turns  last sign-in {}{}",
                    s("email"),
                    s("name"),
                    s("role"),
                    if u["blocked"] == true {
                        "blocked"
                    } else if u["email_verified"] == false {
                        "unverified"
                    } else {
                        "active"
                    },
                    ways.join(","),
                    u["sessions"],
                    u["apps"],
                    u["turns"],
                    u["last_sign_in"].as_str().unwrap_or("never"),
                    client_text(u).map(|c| format!("  {c}")).unwrap_or_default()
                );
            }
            println!("{} of {total} accounts", users.len());
        }
    }
    Ok(())
}

/// The app a person used last, as "0.9.1 on windows x86_64" ("+1" when there are others).
fn client_text(u: &Value) -> Option<String> {
    let all = u["clients"].as_array()?;
    let c = all.first()?;
    let (v, os) = (c["app_version"].as_str()?, c["os"].as_str()?);
    let one = match (v.is_empty(), os.is_empty()) {
        (false, false) => format!("{v} on {os}"),
        (false, true) => v.to_string(),
        _ => os.to_string(),
    };
    Some(match all.len() {
        1 => one,
        n => format!("{one} +{}", n - 1),
    })
}

// ------------------------------------------------------------ model logins

/// The model logins, through the server's own code. `list` and `users` never
/// show an API key.
fn model_logins(a: &Args, format: Format) -> Result<(), Fail> {
    let fail = |e: String| {
        if e.starts_with("no ") {
            Fail::Missing(e)
        } else if e.starts_with("a model login needs") {
            Fail::Usage(e)
        } else {
            Fail::Other(e)
        }
    };
    let usage = |text: &str| Fail::Usage(format!("usage: tinker-cli model-logins {text}"));
    match (a.command.as_str(), &a.words[..]) {
        ("list", []) => {
            let logins = open_auth(&accounts_file(a)?)?
                .model_logins()
                .map_err(fail)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = logins
                        .iter()
                        .map(|l| {
                            json!({ "name": l.name, "provider": l.provider, "base_url": l.base_url,
                                    "model": l.model, "context_window": l.context_window,
                                    "has_api_key": !l.api_key.is_empty(),
                                    "default": l.is_default })
                        })
                        .collect();
                    println!("{}", json!({ "count": list.len(), "model_logins": list }));
                }
                Format::Text => {
                    if logins.is_empty() {
                        println!("no model logins yet; add one with: tinker-cli model-logins add");
                    }
                    for l in &logins {
                        println!(
                            "{}{}  provider={}  model={}  context_window={}  base_url={}  api_key={}",
                            l.name,
                            if l.is_default { " (default)" } else { "" },
                            l.provider,
                            if l.model.is_empty() { "-" } else { &l.model },
                            match l.context_window {
                                0 => "auto".to_string(),
                                n => n.to_string(),
                            },
                            if l.base_url.is_empty() {
                                "-"
                            } else {
                                &l.base_url
                            },
                            if l.api_key.is_empty() { "none" } else { "set" },
                        );
                    }
                }
            }
        }
        ("users", []) => {
            let rows = open_auth(&accounts_file(a)?)?
                .model_login_assignments()
                .map_err(fail)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = rows
                        .iter()
                        .map(|(e, m)| json!({ "email": e, "model_login": m }))
                        .collect();
                    println!("{}", json!({ "count": list.len(), "users": list }));
                }
                Format::Text => {
                    for (email, login) in rows {
                        println!("{email}  {}", if login.is_empty() { "-" } else { &login });
                    }
                }
            }
        }
        ("add", [name]) => {
            let provider = a.provider.clone().ok_or_else(|| {
                usage("add <name> --provider <p> [--api-key <key>|-] [--base-url <url>] [--model <m>] [--context-window <tokens>|auto]")
            })?;
            let api_key = api_key(a)?.unwrap_or_default();
            let base_url = a.base_url.clone().unwrap_or_default();
            let model = a.model.clone().unwrap_or_default();
            change(a, format, "model-logins.add", name, |auth| {
                auth.save_model_login(&tenkts_server::ModelLogin {
                    name: name.clone(),
                    provider: provider.clone(),
                    api_key,
                    base_url: base_url.clone(),
                    model: model.clone(),
                    context_window: a.context_window.unwrap_or(NEW_LOGIN_WINDOW),
                    is_default: false,
                })
                .map_err(fail)?;
                // Never the key: this goes to the audit log too.
                Ok((
                    json!({ "name": name, "saved": true, "provider": provider,
                            "model": model, "base_url": base_url,
                            "context_window": a.context_window.unwrap_or(NEW_LOGIN_WINDOW) }),
                    format!("model login {name} saved ({provider})"),
                ))
            })?;
        }
        ("edit", [name]) => {
            let edit = tenkts_server::ModelLoginChange {
                name: a.rename.clone(),
                provider: a.provider.clone(),
                api_key: api_key(a)?,
                base_url: a.base_url.clone(),
                model: a.model.clone(),
                context_window: a.context_window,
            };
            change(a, format, "model-logins.edit", name, |auth| {
                let now = auth.update_model_login(name, &edit).map_err(fail)?;
                // What changed, never the key: this goes to the audit log too.
                let mut what = json!({ "name": now, "updated": true,
                                       "api_key_changed": edit.api_key.is_some() });
                for (k, v) in [
                    ("provider", &edit.provider),
                    ("base_url", &edit.base_url),
                    ("model", &edit.model),
                ] {
                    if let Some(v) = v {
                        what[k] = json!(v);
                    }
                }
                if let Some(w) = edit.context_window {
                    what["context_window"] = json!(w);
                }
                if now != *name {
                    what["renamed_from"] = json!(name);
                }
                Ok((what, format!("model login {now} updated")))
            })?
        }
        ("remove", [name]) => change(a, format, "model-logins.remove", name, |auth| {
            let moved = auth.remove_model_login(name).map_err(fail)?;
            Ok((
                json!({ "name": name, "removed": true, "users_moved_to_default": moved }),
                format!("model login {name} removed; {moved} people moved to the default"),
            ))
        })?,
        ("set-default", [name]) => change(a, format, "model-logins.set-default", name, |auth| {
            auth.set_default_model_login(name).map_err(fail)?;
            Ok((
                json!({ "name": name, "default": true }),
                format!("{name} is now the default model login"),
            ))
        })?,
        ("assign", [email, name]) => {
            let email = email.trim().to_lowercase();
            change(a, format, "model-logins.assign", &email, |auth| {
                auth.assign_model_login(&email, name).map_err(fail)?;
                Ok((
                    json!({ "email": email, "model_login": name }),
                    format!("{email} now uses {name}"),
                ))
            })?
        }
        ("providers", []) => {
            let list: Vec<Value> = PROVIDERS
                .iter()
                .map(|(key, name, url, needs_key)| {
                    let models: Vec<Value> = if *key == "anthropic" {
                        ANTHROPIC_MODELS
                            .iter()
                            .map(|(id, name)| json!({ "id": id, "name": name }))
                            .collect()
                    } else {
                        Vec::new()
                    };
                    json!({ "key": key, "name": name, "base_url": url,
                            "needs_key": needs_key, "models": models })
                })
                .collect();
            match format {
                Format::Json | Format::Jsonl => {
                    println!("{}", json!({ "count": list.len(), "providers": list }))
                }
                Format::Text => {
                    for p in &list {
                        println!(
                            "{:<12} {:<38} {}",
                            p["key"].as_str().unwrap_or(""),
                            p["name"].as_str().unwrap_or(""),
                            p["base_url"].as_str().unwrap_or("")
                        );
                    }
                }
            }
        }
        ("models", rest) if rest.len() <= 1 => {
            let saved = match rest {
                [name] => Some(
                    open_auth(&accounts_file(a)?)?
                        .model_logins()
                        .map_err(fail)?
                        .into_iter()
                        .find(|l| l.name == *name)
                        .ok_or_else(|| Fail::Missing(format!("no model login named {name}")))?,
                ),
                _ => None,
            };
            let provider = a
                .provider
                .clone()
                .or_else(|| saved.as_ref().map(|l| l.provider.clone()))
                .ok_or_else(|| usage("models <name>, or models --provider <p> [--api-key <key>|-] [--base-url <url>]"))?;
            let key = match api_key(a)? {
                Some(k) => k,
                None => saved
                    .as_ref()
                    .map(|l| l.api_key.clone())
                    .unwrap_or_default(),
            };
            let base_url = a
                .base_url
                .clone()
                .or_else(|| saved.as_ref().map(|l| l.base_url.clone()))
                .unwrap_or_default();
            let base_url = base_address(&provider, &base_url);
            let models = list_models(&provider, &base_url, &key).map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = models
                        .iter()
                        .map(|(id, name)| json!({ "id": id, "name": name }))
                        .collect();
                    println!(
                        "{}",
                        json!({ "provider": provider, "base_url": base_url,
                                "count": list.len(), "models": list })
                    );
                }
                Format::Text => {
                    for (id, name) in &models {
                        if id == name {
                            println!("{id}");
                        } else {
                            println!("{id:<40} {name}");
                        }
                    }
                    println!("{} models at {base_url}", models.len());
                }
            }
        }
        ("list" | "users" | "providers", _) => return Err(usage(&a.command)),
        ("models", _) => return Err(usage("models [<name>] [options]")),
        ("add", _) => return Err(usage("add <name> --provider <p> [options]")),
        ("remove" | "set-default" | "edit", _) => {
            return Err(usage(&format!("{} <name>", a.command)))
        }
        _ => return Err(usage("assign <email> <name>")),
    }
    Ok(())
}

/// The providers the app knows: key, name, usual address, whether it needs an
/// API key. Kept in step with `core/src/provider.rs`; `custom` and
/// `custom:<name>` are any OpenAI-compatible address.
const PROVIDERS: [(&str, &str, &str, bool); 7] = [
    (
        "anthropic",
        "Anthropic (Claude)",
        "https://api.anthropic.com",
        true,
    ),
    ("openai", "OpenAI", "https://api.openai.com/v1", true),
    (
        "opencode-go",
        "OpenCode Go",
        "https://opencode.ai/zen/go/v1",
        true,
    ),
    ("mistral", "Mistral", "https://api.mistral.ai/v1", true),
    (
        "openrouter",
        "OpenRouter",
        "https://openrouter.ai/api/v1",
        true,
    ),
    (
        "local",
        "Local (Ollama, LM Studio, llama.cpp)",
        "http://localhost:1234/v1",
        false,
    ),
    ("custom", "Custom OpenAI-compatible", "", false),
];

/// What the app offers when Anthropic does not list its models (`ui/js/commands/account.js`).
const ANTHROPIC_MODELS: [(&str, &str); 4] = [
    ("claude-opus-5-5", "Claude Opus 5.5"),
    ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
    ("claude-haiku-4-5", "Claude Haiku 4.5"),
    ("claude-fable-5-1", "Claude Fable 5.1"),
];

/// The address to talk to: the one given, else the provider's usual one.
fn base_address(provider: &str, base_url: &str) -> String {
    let given = base_url.trim().trim_end_matches('/');
    if !given.is_empty() {
        return given.to_string();
    }
    PROVIDERS
        .iter()
        .find(|p| p.0 == provider)
        .map(|p| p.2.to_string())
        .unwrap_or_default()
}

/// Ask a provider which models it has, the way the app does (`list_models` in
/// `core/src/llm`): Anthropic's own API, else the OpenAI-compatible `/models`.
/// Returns `(id, name)`s.
fn list_models(provider: &str, base_url: &str, key: &str) -> Result<Vec<(String, String)>, String> {
    if base_url.is_empty() {
        return Err(format!("{provider} needs a base url"));
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent(concat!("tinker-cli/", env!("CARGO_PKG_VERSION")))
        .build();
    let anthropic = provider == "anthropic";
    // OpenRouter also lists models without tool calling, which cannot run a turn.
    let query = if provider == "openrouter" {
        "?supported_parameters=tools"
    } else {
        ""
    };
    let request = if anthropic {
        if key.is_empty() {
            return Err("Anthropic needs an API key".into());
        }
        agent
            .get(&format!("{base_url}/v1/models?limit=100"))
            .set("x-api-key", key)
            .set("anthropic-version", "2023-06-01")
    } else if key.is_empty() {
        agent.get(&format!("{base_url}/models{query}"))
    } else {
        agent
            .get(&format!("{base_url}/models{query}"))
            .set("Authorization", &format!("Bearer {key}"))
    };
    let v: Value = match request.call() {
        Ok(r) => r
            .into_json()
            .map_err(|e| format!("{base_url} did not answer with a list of models: {e}"))?,
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            let said = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| {
                    v["error"]["message"]
                        .as_str()
                        .or_else(|| v["error"].as_str())
                        .or_else(|| v["message"].as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| body.chars().take(300).collect());
            return Err(format!("{provider} refused ({code}): {}", said.trim()));
        }
        Err(e) => return Err(format!("cannot reach {base_url}: {e}")),
    };
    let mut models: Vec<(String, String)> = v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let id = m["id"].as_str()?.to_string();
            let name = m["display_name"]
                .as_str()
                .or_else(|| m["name"].as_str())
                .unwrap_or(&id)
                .to_string();
            Some((id, name))
        })
        .collect();
    // Anthropic lists the newest first; the others in no order.
    if !anthropic {
        models.sort();
    }
    Ok(models)
}

/// `--api-key`: the key, read from stdin for `-`; `None` when not given.
/// The context window a model login is added with when `--context-window` is not given.
const NEW_LOGIN_WINDOW: u64 = 1_000_000;

/// A context window as typed: tokens (`200000`, `200k`, `1m`), or `0`/`auto`
/// for the usual one for the model.
fn parse_window(v: &str) -> Result<u64, Fail> {
    let v = v.trim().to_ascii_lowercase().replace(['_', ','], "");
    if v == "auto" || v == "0" {
        return Ok(0);
    }
    let (digits, times) = match v.strip_suffix('k') {
        Some(d) => (d, 1_000),
        None => match v.strip_suffix('m') {
            Some(d) => (d, 1_000_000),
            None => (v.as_str(), 1),
        },
    };
    match digits.parse::<f64>() {
        Ok(n) if n > 0.0 && (n * times as f64) >= 8_192.0 && (n * times as f64) <= 10_000_000.0 => {
            Ok((n * times as f64).round() as u64)
        }
        _ => Err(Fail::Usage(format!(
            "--context-window wants a number of tokens from 8192 to 10000000 (or 200k, 1m), or auto; not {v:?}"
        ))),
    }
}

fn api_key(a: &Args) -> Result<Option<String>, Fail> {
    Ok(match a.api_key.as_deref() {
        Some("-") => {
            let mut line = String::new();
            std::io::stdin()
                .read_line(&mut line)
                .map_err(|e| Fail::Other(format!("cannot read the key: {e}")))?;
            Some(line.trim().to_string())
        }
        Some(k) => Some(k.to_string()),
        None => None,
    })
}

// ------------------------------------------------------------ billing

/// Prices, credit and what accounts spent on the model.
/// `apple` or `google`, as the store commands name them.
fn store_named(word: &str) -> Result<tenkts_server::auth::store_billing::Store, Fail> {
    tenkts_server::auth::store_billing::Store::from_key(word)
        .ok_or_else(|| Fail::Usage(format!("the stores are apple and google, not \"{word}\"")))
}

fn billing(a: &Args, format: Format) -> Result<(), Fail> {
    use tenkts_server::auth::metering::{format_usd, parse_usd, Price};
    let dollars = |flag: &str, v: &str| {
        parse_usd(v).ok_or_else(|| {
            Fail::Usage(format!(
                "{flag} is an amount in dollars like 1.25, not \"{v}\""
            ))
        })
    };
    match (a.command.as_str(), &a.words[..]) {
        ("prices", []) => {
            let prices = open_auth(&accounts_file(a)?)?
                .model_prices()
                .map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = prices
                        .iter()
                        .map(|p| {
                            json!({ "model": p.model, "login": p.login, "since": p.since, "input": format_usd(p.input),
                                    "output": format_usd(p.output), "cache_read": format_usd(p.cache_read),
                                    "cache_write": format_usd(p.cache_write) })
                        })
                        .collect();
                    println!("{}", json!({ "prices": list }));
                }
                Format::Text => {
                    if prices.is_empty() {
                        println!("no prices yet; add one with: tinker-cli billing set-price");
                    }
                    for p in &prices {
                        let on = if p.login.is_empty() {
                            String::new()
                        } else {
                            format!(" on {}", p.login)
                        };
                        println!(
                            "{}{on}  input={}  output={}  cache-read={}  cache-write={}  (per million tokens)",
                            p.model,
                            format_usd(p.input),
                            format_usd(p.output),
                            format_usd(p.cache_read),
                            format_usd(p.cache_write)
                        );
                    }
                }
            }
        }
        ("set-price", [model]) => {
            let rate = |flag: &str, v: &Option<String>| -> Result<i64, Fail> {
                let v = v.as_deref().ok_or_else(|| {
                    Fail::Usage(format!(
                        "usage: tinker-cli billing set-price <model> [--login <name>] --input <usd> --output <usd> --cache-read <usd> --cache-write <usd>; {flag} is missing"
                    ))
                })?;
                dollars(flag, v)
            };
            let login = a.login.clone().unwrap_or_default().trim().to_string();
            let price = Price {
                model: model.clone(),
                login: login.clone(),
                since: 0,
                input: rate("--input", &a.input)?,
                output: rate("--output", &a.output)?,
                cache_read: rate("--cache-read", &a.cache_read)?,
                cache_write: rate("--cache-write", &a.cache_write)?,
            };
            change(a, format, "billing.set-price", model, |auth| {
                auth.set_model_price(&price).map_err(Fail::Other)?;
                Ok((
                    json!({ "model": model, "login": login, "input": format_usd(price.input),
                            "output": format_usd(price.output),
                            "cache_read": format_usd(price.cache_read),
                            "cache_write": format_usd(price.cache_write) }),
                    if login.is_empty() {
                        format!("{model} has a new price")
                    } else {
                        format!("{model} has a new price on {login}")
                    }
                ))
            })?
        }
        ("clear-price", [model]) => {
            let login = a.login.clone().unwrap_or_default().trim().to_string();
            change(a, format, "billing.clear-price", model, |auth| {
                if !auth.clear_model_price(model, &login).map_err(Fail::Other)? {
                    return Err(Fail::Other(if login.is_empty() {
                        format!("{model} has no price of its own")
                    } else {
                        format!("{login} has no price of its own for {model}")
                    }));
                }
                Ok((
                    json!({ "model": model, "login": login }),
                    if login.is_empty() {
                        format!("{model} has no price now: free on logins without their own")
                    } else {
                        format!("{login} pays the price of {model} again")
                    },
                ))
            })?
        }
        ("setup", [from]) => {
            use tenkts_server::auth::billing::{BillingSetup, Pack, PaddleSetting, Plan};
            if from != "-" {
                return Err(Fail::Usage(
                    "usage: tinker-cli billing setup - (the setup as JSON on stdin; see --help)".into(),
                ));
            }
            let mut text = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                .map_err(|e| Fail::Other(format!("cannot read the setup: {e}")))?;
            let v: Value = serde_json::from_str(&text)
                .map_err(|e| Fail::Usage(format!("the setup is not JSON: {e}")))?;
            let word = |item: &Value, key: &str| match &item[key] {
                Value::String(s) => s.trim().to_string(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            };
            let money = |item: &Value, key: &str, what: &str| -> Result<i64, Fail> {
                let w = word(item, key);
                dollars(what, &w)
            };
            let mut setup = BillingSetup::default();
            for (key, setting) in [
                ("environment", PaddleSetting::Environment),
                ("api_key", PaddleSetting::ApiKey),
                ("webhook_secret", PaddleSetting::WebhookSecret),
                ("client_token", PaddleSetting::ClientToken),
                ("checkout_url", PaddleSetting::CheckoutUrl),
            ] {
                if let Some(value) = v[key].as_str() {
                    setup.settings.push((setting, value.to_string()));
                }
            }
            if let Some(list) = v["packs"].as_array() {
                let mut packs = Vec::new();
                for p in list {
                    packs.push(Pack {
                        key: word(p, "key"),
                        name: word(p, "name"),
                        price_id: word(p, "price_id"),
                        credit: money(p, "credit", &format!("the credit of pack {}", word(p, "key")))?,
                        sort: 0,
                    });
                }
                setup.packs = Some(packs);
            }
            if let Some(list) = v["plans"].as_array() {
                let mut plans = Vec::new();
                for p in list {
                    plans.push(Plan {
                        key: word(p, "key"),
                        name: word(p, "name"),
                        price_id: word(p, "price_id"),
                        model_login: word(p, "model_login"),
                        monthly_credit: money(p, "monthly_credit", &format!("the monthly credit of plan {}", word(p, "key")))?,
                        sort: 0,
                    });
                }
                setup.plans = Some(plans);
            }
            let (settings, packs, plans) = (
                setup.settings.len(),
                setup.packs.as_ref().map(Vec::len),
                setup.plans.as_ref().map(Vec::len),
            );
            change(a, format, "billing.setup", "paddle", |auth| {
                auth.billing_setup(&setup).map_err(Fail::Usage)?;
                let problems = auth.paddle_config().map_err(Fail::Other)?.problems();
                let mut said = format!("{settings} Paddle settings saved");
                if let Some(n) = packs {
                    said += &format!(", {n} packs on sale");
                }
                if let Some(n) = plans {
                    said += &format!(", {n} plans on sale");
                }
                said += &if problems.is_empty() {
                    "; ready to take payments".to_string()
                } else {
                    format!("; not ready: {}", problems.join("; "))
                };
                Ok((
                    json!({ "settings": settings, "packs": packs, "plans": plans,
                            "ready": problems.is_empty(), "problems": problems }),
                    said,
                ))
            })?
        }
        ("plans", []) => {
            let plans = open_auth(&accounts_file(a)?)?
                .billing_plans()
                .map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = plans
                        .iter()
                        .map(|p| json!({ "key": p.key, "name": p.name, "price_id": p.price_id,
                                         "model_login": p.model_login,
                                         "monthly_credit": format_usd(p.monthly_credit) }))
                        .collect();
                    println!("{}", json!({ "plans": list }));
                }
                Format::Text => {
                    if plans.is_empty() {
                        println!("no plans on sale; add one with: tinker-cli billing plan-set");
                    }
                    for p in &plans {
                        let login = if p.model_login.is_empty() { "(default login)" } else { &p.model_login };
                        println!(
                            "{}  {}  {}  {}  gives {} a month",
                            p.key, p.name, p.price_id, login, format_usd(p.monthly_credit)
                        );
                    }
                }
            }
        }
        ("plan-set", [key, price_id, credit]) => {
            use tenkts_server::auth::billing::Plan;
            let plan = Plan {
                key: key.clone(),
                name: a.name.clone().unwrap_or_default(),
                price_id: price_id.clone(),
                model_login: a.model_login.clone().unwrap_or_default(),
                monthly_credit: dollars("the monthly credit", credit)?,
                sort: 0,
            };
            change(a, format, "billing.plan-set", key, |auth| {
                auth.set_billing_plan(&plan).map_err(Fail::Usage)?;
                Ok((
                    json!({ "key": plan.key, "price_id": plan.price_id, "model_login": plan.model_login,
                            "monthly_credit": format_usd(plan.monthly_credit) }),
                    format!("{key} is on sale and gives {} a month", format_usd(plan.monthly_credit)),
                ))
            })?
        }
        ("plan-remove", [key]) => change(a, format, "billing.plan-remove", key, |auth| {
            auth.remove_billing_plan(key).map_err(Fail::Missing)?;
            Ok((json!({ "key": key }), format!("{key} is no longer on sale")))
        })?,
        ("subscriptions", []) => {
            let list = open_auth(&accounts_file(a)?)?
                .subscriptions(a.user.as_deref())
                .map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let rows: Vec<Value> = list
                        .iter()
                        .map(|(email, s)| json!({ "email": email, "subscription": s.subscription_id,
                                                  "plan": s.plan, "status": s.status,
                                                  "period_ends_at": s.period_ends_at,
                                                  "scheduled_change": s.scheduled_change }))
                        .collect();
                    println!("{}", json!({ "subscriptions": rows }));
                }
                Format::Text => {
                    for (email, s) in &list {
                        println!(
                            "{email}  {}  {}  {}  until {}{}",
                            s.subscription_id,
                            s.plan,
                            s.status,
                            s.period_ends_at,
                            if s.scheduled_change.is_empty() { String::new() } else { format!("  then {}", s.scheduled_change) }
                        );
                    }
                }
            }
        }
        ("packs", []) => {
            let packs = open_auth(&accounts_file(a)?)?
                .billing_packs()
                .map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = packs
                        .iter()
                        .map(|p| json!({ "key": p.key, "name": p.name, "price_id": p.price_id,
                                         "credit": format_usd(p.credit) }))
                        .collect();
                    println!("{}", json!({ "packs": list }));
                }
                Format::Text => {
                    if packs.is_empty() {
                        println!("no packs on sale; add one with: tinker-cli billing pack-set");
                    }
                    for p in &packs {
                        println!("{}  {}  {}  gives {}", p.key, p.name, p.price_id, format_usd(p.credit));
                    }
                }
            }
        }
        ("pack-set", [key, price_id, credit]) => {
            use tenkts_server::auth::billing::Pack;
            let pack = Pack {
                key: key.clone(),
                name: a.name.clone().unwrap_or_default(),
                price_id: price_id.clone(),
                credit: dollars("the credit", credit)?,
                sort: 0,
            };
            change(a, format, "billing.pack-set", key, |auth| {
                auth.set_billing_pack(&pack).map_err(Fail::Usage)?;
                Ok((
                    json!({ "key": pack.key, "price_id": pack.price_id, "credit": format_usd(pack.credit) }),
                    format!("{key} is on sale and gives {}", format_usd(pack.credit)),
                ))
            })?
        }
        ("pack-remove", [key]) => change(a, format, "billing.pack-remove", key, |auth| {
            auth.remove_billing_pack(key).map_err(Fail::Missing)?;
            Ok((json!({ "key": key }), format!("{key} is no longer on sale")))
        })?,
        ("purchases", []) => {
            let list = open_auth(&accounts_file(a)?)?
                .purchases(a.user.as_deref())
                .map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let rows: Vec<Value> = list
                        .iter()
                        .map(|p| json!({ "transaction": p.transaction_id, "email": p.email, "kind": p.kind,
                                         "item": p.item, "credit": format_usd(p.credit), "amount": p.amount,
                                         "currency": p.currency, "status": p.status, "at": p.created_at }))
                        .collect();
                    println!("{}", json!({ "purchases": rows }));
                }
                Format::Text => {
                    for p in &list {
                        println!(
                            "{}  {}  {} {}  {}  {}",
                            p.transaction_id, p.email, p.kind, p.item, format_usd(p.credit), p.status
                        );
                    }
                }
            }
        }
        ("paddle", []) => {
            let auth = open_auth(&accounts_file(a)?)?;
            let shown = auth.paddle_settings_shown().map_err(Fail::Other)?;
            let problems = auth.paddle_config().map_err(Fail::Other)?.problems();
            match format {
                Format::Json | Format::Jsonl => {
                    let settings: Vec<Value> = shown
                        .iter()
                        .map(|s| json!({ "setting": s.key, "value": s.value, "set_at": s.set_at }))
                        .collect();
                    println!(
                        "{}",
                        json!({ "settings": settings, "ready": problems.is_empty(), "problems": problems })
                    );
                }
                Format::Text => {
                    for s in &shown {
                        let value = if s.value.is_empty() { "(not set)" } else { &s.value };
                        println!("{:<15} {value}", s.key);
                    }
                    if problems.is_empty() {
                        println!("ready: the server can take payments");
                    }
                    for p in problems {
                        println!("not ready: {p}");
                    }
                }
            }
        }
        ("stores", []) => {
            use tenkts_server::auth::store_billing::Store;
            let auth = open_auth(&accounts_file(a)?)?;
            let mut out = serde_json::Map::new();
            for store in Store::ALL {
                let shown = auth.store_settings_shown(store).map_err(Fail::Other)?;
                let problems = auth.store_problems(store).map_err(Fail::Other)?;
                let packs = auth.store_packs(Some(store)).map_err(Fail::Other)?.len();
                let ready = problems.is_empty() && packs > 0;
                match format {
                    Format::Json | Format::Jsonl => {
                        let settings: Vec<Value> = shown
                            .iter()
                            .map(|s| json!({ "setting": s.key, "value": s.value, "set_at": s.set_at }))
                            .collect();
                        out.insert(
                            store.key().into(),
                            json!({ "settings": settings, "packs": packs, "ready": ready, "problems": problems }),
                        );
                    }
                    Format::Text => {
                        println!("{}", store.title());
                        for s in &shown {
                            let value = if s.value.is_empty() { "(not set)" } else { &s.value };
                            println!("  {:<16} {value}", s.key);
                        }
                        println!("  {packs} packs on sale");
                        if ready {
                            println!("  ready: the apps can buy credit here");
                        }
                        for p in problems {
                            println!("  not ready: {p}");
                        }
                        if packs == 0 {
                            println!("  not ready: no packs; add one with: tinker-cli billing store-pack-set");
                        }
                    }
                }
            }
            if !matches!(format, Format::Text) {
                println!("{}", Value::Object(out));
            }
        }
        ("apple-set" | "google-set", [setting, value]) => {
            use tenkts_server::auth::store_billing::{Store, StoreSetting};
            let store = if a.command == "apple-set" { Store::Apple } else { Store::Google };
            let setting = StoreSetting::from_key(store, setting).ok_or_else(|| {
                let keys: Vec<&str> = StoreSetting::of(store).map(|s| s.key()).collect();
                Fail::Usage(format!(
                    "the {} settings are {}, not \"{setting}\"",
                    store.key(),
                    keys.join(", ")
                ))
            })?;
            // A key file is several lines: "-" reads all of stdin.
            let value = if value == "-" {
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                    .map_err(|e| Fail::Other(format!("cannot read stdin: {e}")))?;
                text
            } else {
                value.clone()
            };
            let action = format!("billing.{}", a.command);
            change(a, format, &action, setting.key(), |auth| {
                auth.set_store_setting(setting, &value).map_err(Fail::Usage)?;
                let cleared = value.trim().is_empty();
                Ok((
                    json!({ "store": store.key(), "setting": setting.key(), "cleared": cleared }),
                    format!(
                        "the {} {} is {}",
                        store.key(),
                        setting.key(),
                        if cleared { "cleared" } else { "set" }
                    ),
                ))
            })?
        }
        ("store-packs", []) => {
            let packs = open_auth(&accounts_file(a)?)?
                .store_packs(None)
                .map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = packs
                        .iter()
                        .map(|p| json!({ "store": p.store, "product_id": p.product_id, "name": p.name,
                                         "credit": format_usd(p.credit) }))
                        .collect();
                    println!("{}", json!({ "packs": list }));
                }
                Format::Text => {
                    if packs.is_empty() {
                        println!("no store packs; add one with: tinker-cli billing store-pack-set");
                    }
                    for p in &packs {
                        println!("{}  {}  {}  gives {}", p.store.key(), p.product_id, p.name, format_usd(p.credit));
                    }
                }
            }
        }
        ("store-pack-set", [store, product_id, credit]) => {
            let store = store_named(store)?;
            let credit = dollars("the credit", credit)?;
            let name = a.name.clone().unwrap_or_default();
            change(a, format, "billing.store-pack-set", product_id, |auth| {
                auth.set_store_pack(store, product_id, &name, credit)
                    .map_err(Fail::Usage)?;
                Ok((
                    json!({ "store": store.key(), "product_id": product_id, "credit": format_usd(credit) }),
                    format!("{} {product_id} gives {}", store.title(), format_usd(credit)),
                ))
            })?
        }
        ("store-pack-remove", [store, product_id]) => {
            let store = store_named(store)?;
            change(a, format, "billing.store-pack-remove", product_id, |auth| {
                auth.remove_store_pack(store, product_id).map_err(Fail::Missing)?;
                Ok((
                    json!({ "store": store.key(), "product_id": product_id }),
                    format!("{} {product_id} is no longer on sale", store.title()),
                ))
            })?
        }
        ("paddle-set", [setting, value]) => {
            use tenkts_server::auth::billing::PaddleSetting;
            let setting = PaddleSetting::from_key(setting).ok_or_else(|| {
                let keys: Vec<&str> = PaddleSetting::ALL.iter().map(|s| s.key()).collect();
                Fail::Usage(format!(
                    "the Paddle settings are {}, not \"{setting}\"",
                    keys.join(", ")
                ))
            })?;
            let value = password_word(value)?;
            change(a, format, "billing.paddle-set", setting.key(), |auth| {
                auth.set_paddle_setting(setting, &value).map_err(Fail::Usage)?;
                let cleared = value.trim().is_empty();
                Ok((
                    json!({ "setting": setting.key(), "cleared": cleared }),
                    if cleared {
                        format!("the Paddle {} is cleared", setting.key())
                    } else {
                        format!("the Paddle {} is set", setting.key())
                    },
                ))
            })?
        }
        ("credit", [email, amount]) => {
            let amount = dollars("the amount", amount)?;
            let email = email.trim().to_lowercase();
            let note = a.notes.clone().unwrap_or_default();
            change(a, format, "billing.credit", &email, |auth| {
                let balance = auth.add_model_credit(&email, amount, &note).map_err(|e| {
                    if e.starts_with("no ") {
                        Fail::Missing(e)
                    } else {
                        Fail::Other(e)
                    }
                })?;
                Ok((
                    json!({ "email": email, "amount": format_usd(amount),
                            "balance": format_usd(balance), "notes": note }),
                    format!("{email} now has {}", format_usd(balance)),
                ))
            })?
        }
        ("credit-all", [amount]) => {
            let amount = dollars("the amount", amount)?;
            if amount <= 0 {
                return Err(Fail::Usage(
                    "credit-all adds an amount above zero; take credit away one person at a time with credit"
                        .into(),
                ));
            }
            let note = a.notes.clone().unwrap_or_default();
            change(a, format, "billing.credit-all", "everyone", |auth| {
                let accounts = auth
                    .add_model_credit_to_all(amount, &note)
                    .map_err(Fail::Other)?;
                Ok((
                    json!({ "amount": format_usd(amount), "accounts": accounts, "notes": note }),
                    format!("{} added to the credit of {accounts} accounts", format_usd(amount)),
                ))
            })?
        }
        ("balance", []) => {
            let rows = open_auth(&accounts_file(a)?)?
                .model_balances(a.user.as_deref())
                .map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = rows
                        .iter()
                        .map(|(e, b)| json!({ "email": e, "balance": format_usd(*b) }))
                        .collect();
                    println!("{}", json!({ "balances": list }));
                }
                Format::Text => {
                    for (email, balance) in rows {
                        println!("{email}  {}", format_usd(balance));
                    }
                }
            }
        }
        ("usage", []) => {
            let rows = open_auth(&accounts_file(a)?)?
                .model_usage(a.user.as_deref(), a.since, a.until)
                .map_err(Fail::Other)?;
            let total: i64 = rows.iter().map(|r| r.cost).sum();
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = rows
                        .iter()
                        .map(|r| {
                            json!({ "email": r.email, "model": r.model, "calls": r.calls,
                                    "estimated_calls": r.estimated_calls, "input": r.input,
                                    "output": r.output, "cache_read": r.cache_read,
                                    "cache_write": r.cache_write, "cost": format_usd(r.cost) })
                        })
                        .collect();
                    println!("{}", json!({ "usage": list, "total_cost": format_usd(total) }));
                }
                Format::Text => {
                    for r in &rows {
                        println!(
                            "{}  {}  calls={} (estimated {})  input={}  output={}  cache-read={}  cache-write={}  {}",
                            r.email,
                            r.model,
                            r.calls,
                            r.estimated_calls,
                            r.input,
                            r.output,
                            r.cache_read,
                            r.cache_write,
                            format_usd(r.cost)
                        );
                    }
                    println!("total {}", format_usd(total));
                }
            }
        }
        ("recent", []) => {
            let rows = open_auth(&accounts_file(a)?)?
                .recent_calls()
                .map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = rows
                        .iter()
                        .map(|r| {
                            json!({ "at": iso(r.started_at), "email": r.email, "model": r.model,
                                    "prompt": r.prompt, "streamed_ms": r.streamed_ms,
                                    "complete": r.complete, "charged": r.charged })
                        })
                        .collect();
                    println!("{}", json!({ "calls": list }));
                }
                Format::Text => {
                    for r in &rows {
                        println!(
                            "{}  {}  {}  {:.1}s{}  {}",
                            iso(r.started_at),
                            r.email,
                            r.model,
                            r.streamed_ms as f64 / 1000.0,
                            if r.complete { "" } else { " (cut off)" },
                            r.prompt
                        );
                    }
                }
            }
        }
        _ => {
            return Err(Fail::Usage(
                "usage: tinker-cli billing prices | set-price <model> ... | clear-price <model> [--login <name>] | credit <email> <usd> | credit-all <usd> | balance | usage | recent; see --help"
                    .into(),
            ))
        }
    }
    Ok(())
}

// ------------------------------------------------------------ audit log

fn audit(a: &Args, format: Format) -> Result<(), Fail> {
    let db = read_only(a)?;
    // A server older than the audit log, with no change made since: nothing to show.
    let (total, entries) = if has_table(&db, "audit_log")? {
        let mut sql = vec!["1=1".to_string()];
        let mut vals = Vec::<Sql>::new();
        if let Some(t) = a.since {
            sql.push("at >= ?".into());
            vals.push(Sql::Integer(t));
        }
        if let Some(t) = a.until {
            sql.push("at <= ?".into());
            vals.push(Sql::Integer(t));
        }
        if let Some(n) = a.after_id {
            sql.push("id > ?".into());
            vals.push(Sql::Integer(n));
        }
        if let Some(act) = &a.action {
            // `users` is every users.* action; `users.block` just that one.
            sql.push("(action = ? OR action LIKE ? ESCAPE '\\')".into());
            vals.extend([Sql::Text(act.clone()), Sql::Text(escape(act) + ".%")]);
        }
        if let Some(u) = &a.user {
            sql.push("lower(target) = lower(?)".into());
            vals.push(Sql::Text(u.trim().to_string()));
        }
        if let Some(s) = &a.search {
            sql.push(
                "(actor LIKE ? ESCAPE '\\' OR action LIKE ? ESCAPE '\\' OR target LIKE ? ESCAPE '\\' OR detail LIKE ? ESCAPE '\\')"
                    .into(),
            );
            vals.extend((0..4).map(|_| Sql::Text(like(s))));
        }
        let clause = sql.join(" AND ");
        let total: i64 = db.query_row(
            &format!("SELECT COUNT(*) FROM audit_log WHERE {clause}"),
            params_from_iter(vals.iter()),
            |r| r.get(0),
        )?;
        let order = if a.oldest { "ASC" } else { "DESC" };
        let mut sql = format!(
            "SELECT id, at, actor, action, target, detail, backup FROM audit_log
             WHERE {clause} ORDER BY id {order}"
        );
        let limit = a.limit.unwrap_or(50);
        if limit > 0 {
            sql += &format!(" LIMIT {limit}");
        }
        let entries: Vec<Value> = db
            .prepare(&sql)?
            .query_map(params_from_iter(vals.iter()), |r| {
                let time: i64 = r.get(1)?;
                let detail: String = r.get(5)?;
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "time": time,
                    "at": iso(time),
                    "actor": r.get::<_, String>(2)?,
                    "action": r.get::<_, String>(3)?,
                    "target": r.get::<_, String>(4)?,
                    "detail": serde_json::from_str(&detail).unwrap_or(Value::String(detail)),
                    "backup": r.get::<_, String>(6)?,
                }))
            })?
            .collect::<Result<_, _>>()?;
        (total, entries)
    } else {
        (0, Vec::new())
    };
    match format {
        Format::Json => println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({ "total": total, "count": entries.len(), "entries": entries })
            )
            .unwrap()
        ),
        Format::Jsonl => entries.iter().for_each(|e| println!("{e}")),
        Format::Text => {
            for e in &entries {
                let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
                println!(
                    "#{:<5} {} {:<10} {:<24} {:<32} {}",
                    e["id"],
                    s("at"),
                    s("actor"),
                    s("action"),
                    s("target"),
                    e["detail"]
                );
                if !s("backup").is_empty() {
                    println!("       backup {}", s("backup"));
                }
            }
            println!("{} of {total} matching changes", entries.len());
        }
    }
    Ok(())
}

// ------------------------------------------------------------ feedback

/// The WHERE clause (on `feedback f`) and its values for the filters.
fn feedback_filter(a: &Args) -> (String, Vec<Sql>) {
    let mut sql = vec!["1=1".to_string()];
    let mut vals = Vec::<Sql>::new();
    if !a.stars.is_empty() {
        let marks = vec!["?"; a.stars.len()].join(",");
        sql.push(format!("f.stars IN ({marks})"));
        vals.extend(a.stars.iter().map(|&n| Sql::Integer(n)));
    }
    if let Some(t) = a.since {
        sql.push("f.received_at >= ?".into());
        vals.push(Sql::Integer(t));
    }
    if let Some(t) = a.until {
        sql.push("f.received_at <= ?".into());
        vals.push(Sql::Integer(t));
    }
    if let Some(n) = a.after_id {
        sql.push("f.id > ?".into());
        vals.push(Sql::Integer(n));
    }
    if let Some(v) = &a.version {
        sql.push("f.app_version = ?".into());
        vals.push(Sql::Text(v.clone()));
    }
    if let Some(u) = &a.user {
        sql.push(
            "(f.user_id = ? OR f.user_id IN (SELECT id FROM users WHERE lower(email) = lower(?)))"
                .into(),
        );
        vals.extend([Sql::Text(u.clone()), Sql::Text(u.clone())]);
    }
    if let Some(s) = &a.search {
        sql.push("f.message LIKE ? ESCAPE '\\'".into());
        vals.push(Sql::Text(like(s)));
    }
    (sql.join(" AND "), vals)
}

const FEEDBACK_COLUMNS: &str =
    "f.id, f.received_at, f.stars, f.message, f.app_version, f.os, f.user_id,
    (SELECT email FROM users WHERE id = f.user_id)";

/// One piece of feedback. `cut` shortens the message (the list).
fn feedback_row(r: &rusqlite::Row, cut: Option<usize>) -> rusqlite::Result<Value> {
    let time: i64 = r.get(1)?;
    let mut message: String = r.get(3)?;
    if let Some(n) = cut {
        if message.chars().count() > n {
            message = message.chars().take(n).collect::<String>() + "…";
        }
    }
    Ok(json!({
        "id": r.get::<_, i64>(0)?,
        "time": time,
        "at": iso(time),
        "stars": r.get::<_, i64>(2)?,
        "message": message,
        "app_version": r.get::<_, String>(4)?,
        "os": r.get::<_, String>(5)?,
        "user_id": r.get::<_, Option<String>>(6)?,
        "user": r.get::<_, Option<String>>(7)?,
    }))
}

/// `★★★☆☆`, or `-----` when no stars were picked.
fn star_text(v: &Value) -> String {
    let n = v["stars"].as_i64().unwrap_or(0).clamp(0, 5) as usize;
    if n == 0 {
        "-----".into()
    } else {
        "★".repeat(n) + &"☆".repeat(5 - n)
    }
}

/// Two decimals are plenty for an average of stars.
fn round2(a: f64) -> f64 {
    (a * 100.0).round() / 100.0
}

fn feedback(a: &Args, format: Format) -> Result<(), Fail> {
    let db = read_only(a)?;
    if !has_table(&db, "feedback")? {
        return Err(Fail::Other(
            "no feedback table yet: start the current tenkts-server once".into(),
        ));
    }
    match a.command.as_str() {
        "show" => feedback_show(&db, a, format),
        "summary" => feedback_summary(&db, a, format),
        _ => feedback_list(&db, a, format),
    }
}

fn feedback_show(db: &Connection, a: &Args, format: Format) -> Result<(), Fail> {
    let id =
        a.id.ok_or_else(|| Fail::Usage("show needs a feedback id".into()))?;
    let v = db
        .query_row(
            &format!("SELECT {FEEDBACK_COLUMNS} FROM feedback f WHERE f.id = ?"),
            [id],
            |r| feedback_row(r, None),
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => Fail::Missing(format!("no feedback {id}")),
            e => e.into(),
        })?;
    match format {
        Format::Json => println!("{}", serde_json::to_string_pretty(&v).unwrap()),
        Format::Jsonl => println!("{v}"),
        Format::Text => {
            let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
            println!(
                "#{}  {}  {}  v{}  {}",
                v["id"],
                s("at"),
                star_text(&v),
                s("app_version"),
                s("os")
            );
            println!(
                "user: {}",
                v["user"]
                    .as_str()
                    .or(v["user_id"].as_str())
                    .unwrap_or("(signed out)")
            );
            println!("\n{}", s("message"));
        }
    }
    Ok(())
}

fn feedback_list(db: &Connection, a: &Args, format: Format) -> Result<(), Fail> {
    let (clause, vals) = feedback_filter(a);
    let total: i64 = db.query_row(
        &format!("SELECT COUNT(*) FROM feedback f WHERE {clause}"),
        params_from_iter(vals.iter()),
        |r| r.get(0),
    )?;
    let order = if a.oldest { "ASC" } else { "DESC" };
    let mut sql =
        format!("SELECT {FEEDBACK_COLUMNS} FROM feedback f WHERE {clause} ORDER BY f.id {order}");
    let limit = a.limit.unwrap_or(50);
    if limit > 0 {
        sql += &format!(" LIMIT {limit}");
    }
    let cut = if a.full { None } else { Some(200) };
    let list: Vec<Value> = db
        .prepare(&sql)?
        .query_map(params_from_iter(vals.iter()), |r| feedback_row(r, cut))?
        .collect::<Result<_, _>>()?;
    match format {
        Format::Json => println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({ "total": total, "count": list.len(), "feedback": list })
            )
            .unwrap()
        ),
        Format::Jsonl => list.iter().for_each(|f| println!("{f}")),
        Format::Text => {
            for f in &list {
                let s = |k: &str| f[k].as_str().unwrap_or("").to_string();
                println!(
                    "#{:<5} {} {} {:<28} {}",
                    f["id"],
                    s("at"),
                    star_text(f),
                    f["user"].as_str().unwrap_or("(signed out)"),
                    s("message").replace('\n', " ")
                );
            }
            println!("{} of {total} matching", list.len());
        }
    }
    Ok(())
}

fn feedback_summary(db: &Connection, a: &Args, format: Format) -> Result<(), Fail> {
    let (clause, vals) = feedback_filter(a);
    let (total, rated, average): (i64, i64, Option<f64>) = db.query_row(
        &format!(
            "SELECT COUNT(*), COUNT(NULLIF(f.stars, 0)), AVG(NULLIF(f.stars, 0))
             FROM feedback f WHERE {clause}"
        ),
        params_from_iter(vals.iter()),
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let last_24h: i64 = db.query_row(
        &format!("SELECT COUNT(*) FROM feedback f WHERE {clause} AND f.received_at >= ?"),
        params_from_iter(vals.iter().cloned().chain([Sql::Integer(now() - 86400)])),
        |r| r.get(0),
    )?;
    let mut by_stars = serde_json::Map::new();
    for n in 1..=5 {
        by_stars.insert(n.to_string(), json!(0));
    }
    let counts: Vec<(i64, i64)> = db
        .prepare(&format!(
            "SELECT f.stars, COUNT(*) FROM feedback f WHERE {clause} AND f.stars > 0 GROUP BY 1"
        ))?
        .query_map(params_from_iter(vals.iter()), |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .collect::<Result<_, _>>()?;
    for (n, c) in counts {
        by_stars.insert(n.to_string(), json!(c));
    }
    let by_version: Vec<Value> = db
        .prepare(&format!(
            "SELECT f.app_version, COUNT(*), AVG(NULLIF(f.stars, 0)) FROM feedback f
             WHERE {clause} GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 20"
        ))?
        .query_map(params_from_iter(vals.iter()), |r| {
            Ok(json!({
                "value": r.get::<_, String>(0)?,
                "count": r.get::<_, i64>(1)?,
                "average": r.get::<_, Option<f64>>(2)?.map(round2),
            }))
        })?
        .collect::<Result<_, _>>()?;
    let average = average.map(round2);
    let out = json!({
        "total": total,
        "last_24h": last_24h,
        "rated": rated,
        "average": average,
        "by_stars": by_stars,
        "by_version": by_version,
    });
    match format {
        Format::Json | Format::Jsonl => {
            println!("{}", serde_json::to_string_pretty(&out).unwrap())
        }
        Format::Text => {
            let avg = |a: Option<f64>| a.map_or("-".into(), |a| format!("{a:.2}"));
            println!(
                "{total} sent ({last_24h} in the last 24h), {rated} with stars, average {}",
                avg(average)
            );
            println!("\nby stars:");
            for n in (1..=5).rev() {
                println!(
                    "  {:<5}  {:>6}",
                    "★".repeat(n),
                    out["by_stars"][n.to_string()].as_i64().unwrap_or(0)
                );
            }
            println!("\nby version:");
            for g in &by_version {
                println!(
                    "  {:>6}  v{:<8} average {}",
                    g["count"].as_i64().unwrap_or(0),
                    g["value"].as_str().unwrap_or(""),
                    avg(g["average"].as_f64())
                );
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------ release

/// `release show`, `set` and `clear`: the desktop app's newest version, as the
/// server announces it.
/// The names people publish under (read only), and deleting one with its pages.
fn handles(a: &Args, format: Format) -> Result<(), Fail> {
    if a.command == "delete" {
        let [handle] = &a.words[..] else {
            return Err(Fail::Usage("usage: handles delete <handle>".into()));
        };
        let handle = handle.to_lowercase();
        return change(a, format, "handles.delete", &handle, |auth| {
            let n = auth
                .delete_handle(&handle)
                .ok_or_else(|| Fail::Usage(format!("nobody has the handle {handle}")))?;
            Ok((
                json!({ "handle": handle, "pages_removed": n }),
                format!("deleted the handle {handle} and its {n} page(s)"),
            ))
        });
    }
    let db = read_only(a)?;
    if !has_table(&db, "handles")? || !has_table(&db, "published")? {
        println!(
            "{}",
            if matches!(format, Format::Text) {
                "no handles yet".to_string()
            } else {
                json!({ "total": 0, "handles": [] }).to_string()
            }
        );
        return Ok(());
    }
    let like_text = a.search.as_deref().map(like);
    let mut q = db.prepare(
        "SELECT h.user_id, h.handle, u.email, u.name, u.disabled
         FROM handles h JOIN users u ON u.id = h.user_id
         WHERE ?1 IS NULL OR h.handle LIKE ?1 ESCAPE '\\' OR u.email LIKE ?1 ESCAPE '\\'
         ORDER BY h.handle",
    )?;
    let owners: Vec<(String, String, String, String, bool)> = q
        .query_map([like_text], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut pages_of = db.prepare(
        "SELECT slug, title, length(html), published_at FROM published
         WHERE user_id = ?1 ORDER BY published_at DESC",
    )?;
    let mut rows: Vec<Value> = Vec::new();
    for (id, handle, email, name, blocked) in owners {
        let pages: Vec<Value> = pages_of
            .query_map([&id], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(0)?,
                    "title": r.get::<_, String>(1)?,
                    "bytes": r.get::<_, i64>(2)?,
                    "published": iso(r.get(3)?),
                }))
            })?
            .collect::<Result<_, _>>()?;
        rows.push(json!({
            "handle": handle,
            "owner": email,
            "owner_name": name,
            "blocked": blocked,
            "page_count": pages.len(),
            "pages": pages,
        }));
    }
    match format {
        Format::Json | Format::Jsonl => {
            println!("{}", json!({ "total": rows.len(), "handles": rows }))
        }
        Format::Text => {
            if rows.is_empty() {
                println!("no handles yet");
            }
            for h in &rows {
                println!(
                    "{}  {}  {} page(s)",
                    h["handle"].as_str().unwrap_or(""),
                    h["owner"].as_str().unwrap_or(""),
                    h["page_count"]
                );
            }
        }
    }
    Ok(())
}

/// The themes people made public (read only), and making one private again.
fn themes(a: &Args, format: Format) -> Result<(), Fail> {
    if a.command == "unpublish" {
        let [email, id] = &a.words[..] else {
            return Err(Fail::Usage("usage: themes unpublish <email> <id>".into()));
        };
        let email = email.trim().to_lowercase();
        let target = format!("{email}/{id}");
        return change(a, format, "themes.unpublish", &target, |auth| {
            if !auth.unpublish_theme(&email, id).map_err(Fail::Other)? {
                return Err(Fail::Usage(format!("{email} has no public theme {id}")));
            }
            Ok((
                json!({ "owner": email, "id": id, "unpublished": true }),
                format!("made {id} of {email} private"),
            ))
        });
    }
    let db = read_only(a)?;
    let mut rows: Vec<Value> = Vec::new();
    if has_table(&db, "meta")? {
        let mut q = db.prepare(
            "SELECT u.email, u.name, u.disabled, m.value FROM meta m JOIN users u ON u.id = m.owner
             WHERE m.key = 'custom_themes'",
        )?;
        let owners: Vec<(String, String, bool, String)> = q
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
            .collect::<Result<_, _>>()?;
        let words = a.search.as_deref().map(str::to_lowercase);
        for (email, name, blocked, raw) in owners {
            let themes: Vec<Value> = serde_json::from_str(&raw).unwrap_or_default();
            for t in themes.iter().filter(|t| t["public"] == true) {
                let row = json!({
                    "owner": email,
                    "owner_name": name,
                    "blocked": blocked,
                    "id": t["id"].as_str().unwrap_or_default(),
                    "name": t["name"].as_str().unwrap_or_default(),
                    "about": t["about"].as_str().unwrap_or_default(),
                });
                let fits = words.as_deref().map_or(true, |w| {
                    ["owner", "owner_name", "id", "name", "about"]
                        .iter()
                        .any(|k| row[*k].as_str().unwrap_or("").to_lowercase().contains(w))
                });
                if fits {
                    rows.push(row);
                }
            }
        }
    }
    rows.sort_by_cached_key(|r| {
        (
            r["name"].as_str().unwrap_or("").to_lowercase(),
            r["owner"].as_str().unwrap_or("").to_string(),
        )
    });
    match format {
        Format::Json | Format::Jsonl => {
            println!("{}", json!({ "total": rows.len(), "themes": rows }))
        }
        Format::Text => {
            if rows.is_empty() {
                println!("no themes are public");
            }
            for t in &rows {
                println!(
                    "{}  \"{}\"  {}",
                    t["id"].as_str().unwrap_or(""),
                    t["name"].as_str().unwrap_or(""),
                    t["owner"].as_str().unwrap_or("")
                );
            }
        }
    }
    Ok(())
}

/// The apps published on the web (read only), and taking them down.
fn pages(a: &Args, format: Format) -> Result<(), Fail> {
    if a.command == "take-down" {
        let (handle, slug) = match &a.words[..] {
            [h] => (h.to_lowercase(), None),
            [h, s] => (h.to_lowercase(), Some(s.clone())),
            _ => {
                return Err(Fail::Usage(
                    "usage: pages take-down <handle> [<name>]".into(),
                ))
            }
        };
        let target = match &slug {
            Some(s) => format!("{handle}/{s}"),
            None => handle.clone(),
        };
        return change(a, format, "pages.take-down", &target, |auth| {
            let n = auth.take_down(&handle, slug.as_deref());
            if n == 0 {
                return Err(Fail::Usage(format!("nothing is published at {target}")));
            }
            Ok((
                json!({ "target": target, "taken_down": n }),
                format!("took down {n} page(s) of {target}"),
            ))
        });
    }
    let db = read_only(a)?;
    if !has_table(&db, "published")? {
        println!(
            "{}",
            if matches!(format, Format::Text) {
                "no pages are published".to_string()
            } else {
                json!({ "total": 0, "pages": [] }).to_string()
            }
        );
        return Ok(());
    }
    let like_text = a.search.as_deref().map(like);
    let mut q = db.prepare(
        "SELECT h.handle, p.slug, p.title, length(p.html), p.published_at, u.email
         FROM published p JOIN handles h ON h.user_id = p.user_id JOIN users u ON u.id = p.user_id
         WHERE ?1 IS NULL OR h.handle LIKE ?1 ESCAPE '\' OR p.slug LIKE ?1 ESCAPE '\' OR p.title LIKE ?1 ESCAPE '\'
         ORDER BY p.published_at DESC",
    )?;
    let rows: Vec<Value> = q
        .query_map([like_text], |r| {
            Ok(json!({
                "handle": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "title": r.get::<_, String>(2)?,
                "bytes": r.get::<_, i64>(3)?,
                "published": iso(r.get(4)?),
                "owner": r.get::<_, String>(5)?,
            }))
        })?
        .collect::<Result<_, _>>()?;
    match format {
        Format::Json | Format::Jsonl => {
            println!("{}", json!({ "total": rows.len(), "pages": rows }))
        }
        Format::Text => {
            if rows.is_empty() {
                println!("no pages are published");
            }
            for p in &rows {
                println!(
                    "{}/{}  \"{}\"  {} bytes  {}  ({})",
                    p["handle"].as_str().unwrap_or(""),
                    p["name"].as_str().unwrap_or(""),
                    p["title"].as_str().unwrap_or(""),
                    p["bytes"],
                    p["published"].as_str().unwrap_or(""),
                    p["owner"].as_str().unwrap_or("")
                );
            }
        }
    }
    Ok(())
}

fn release(a: &Args, format: Format) -> Result<(), Fail> {
    let fail = |e: String| {
        if e.contains("version") || e.contains("https") || e.contains("newer") {
            Fail::Usage(e)
        } else {
            Fail::Other(e)
        }
    };
    let platform = match &a.platform {
        None => Platform::Desktop,
        Some(p) => Platform::parse(p).ok_or_else(|| {
            Fail::Usage(format!(
                "--platform is desktop, ios or android, not \"{p}\""
            ))
        })?,
    };
    let name = platform.as_str();
    // The audit names the app unless it is the desktop's, as it was before phones had releases.
    let target = |what: &str| match platform {
        Platform::Desktop => what.to_string(),
        _ => format!("{name} {what}").trim().to_string(),
    };
    match (a.command.as_str(), &a.words[..]) {
        ("set", [version]) => {
            // The page and the minimum stay as they were unless given; the notes do not.
            let before = open_auth(&accounts_file(a)?)?
                .announced_release(platform)
                .map_err(Fail::Other)?
                .map(|(r, _)| r)
                .unwrap_or_default();
            let r = tenkts_store::api::Release {
                latest: version.clone(),
                minimum: a.minimum.clone().unwrap_or(before.minimum),
                url: a.url.clone().unwrap_or(before.url),
                notes: a.notes.clone().unwrap_or_default(),
            };
            change(a, format, "release.set", &target(version), |auth| {
                auth.announce_release(platform, &r).map_err(fail)?;
                let (r, _) = auth
                    .announced_release(platform)
                    .map_err(Fail::Other)?
                    .ok_or_else(|| Fail::Other("the release was not saved".into()))?;
                let required = if r.minimum.is_empty() {
                    String::new()
                } else {
                    format!(" (required below {})", r.minimum)
                };
                Ok((
                    json!({ "platform": name, "latest": r.latest, "minimum": r.minimum, "url": r.url, "notes": r.notes }),
                    format!(
                        "{name} release {} announced; older copies are asked to update{required}",
                        r.latest
                    ),
                ))
            })
        }
        ("clear", []) => change(a, format, "release.clear", &target(""), |auth| {
            let had = auth.withdraw_release(platform).map_err(Fail::Other)?;
            let text = if had {
                format!("the {name} release is no longer announced")
            } else {
                format!("no {name} release was announced")
            };
            Ok((json!({ "platform": name, "cleared": had }), text))
        }),
        ("show", []) => {
            let found = announced_releases(&read_only(a)?)?;
            let one = |r: Option<&(String, String, String, String, i64)>| match r {
                Some((latest, minimum, url, notes, at)) => json!({
                    "latest": latest, "minimum": minimum, "url": url, "notes": notes, "set": iso(*at),
                }),
                None => Value::Null,
            };
            let mut releases = serde_json::Map::new();
            for p in Platform::ALL {
                releases.insert(p.as_str().into(), one(found.get(&p)));
            }
            // `release` and `set` as they were when only the desktop had one.
            let mut release = one(found.get(&platform));
            let set = release
                .as_object_mut()
                .and_then(|r| r.remove("set"))
                .unwrap_or(Value::Null);
            let out = json!({ "releases": releases, "release": release, "set": set });
            let shown: Vec<Platform> = match &a.platform {
                Some(_) => vec![platform],
                None => Platform::ALL.to_vec(),
            };
            match format {
                Format::Json | Format::Jsonl => println!("{out}"),
                Format::Text => {
                    for (i, p) in shown.iter().enumerate() {
                        if i > 0 {
                            println!();
                        }
                        match found.get(p) {
                            Some((latest, minimum, url, notes, at)) => {
                                println!("{}", p.as_str());
                                println!("  latest   {latest}  (announced {})", iso(*at));
                                println!(
                                    "  minimum  {}",
                                    if minimum.is_empty() { "-" } else { minimum }
                                );
                                println!("  download {url}");
                                if !notes.is_empty() {
                                    println!("  notes    {notes}");
                                }
                            }
                            None if *p == Platform::Desktop => println!(
                                "desktop\n  no release announced here (the server may still have TENKTS_SERVER_LATEST_VERSION)"
                            ),
                            None => println!("{}\n  no release announced", p.as_str()),
                        }
                    }
                    if found.is_empty() {
                        println!("\nannounce one with: tinker-cli release set <version> --platform <desktop|ios|android> --url <https page>");
                    }
                }
            }
            Ok(())
        }
        _ => Err(Fail::Usage(
            "usage: tinker-cli release [show] | set <version> [--platform <p>] [--url <page>] [--minimum <v>] [--notes <text>] | clear [--platform <p>]"
                .into(),
        )),
    }
}

/// Every app's announced release (latest, minimum, url, notes, set at), from a
/// database the server has opened since phones had releases, or one from before.
#[allow(clippy::type_complexity)]
fn announced_releases(
    db: &Connection,
) -> Result<HashMap<Platform, (String, String, String, String, i64)>, Fail> {
    let mut found = HashMap::new();
    let sql = if has_table(db, "app_releases")? {
        "SELECT platform, latest, minimum, url, notes, set_at FROM app_releases"
    } else if has_table(db, "app_release")? {
        "SELECT 'desktop', latest, minimum, url, notes, set_at FROM app_release"
    } else {
        return Ok(found);
    };
    let mut q = db.prepare(sql)?;
    let mut rows = q.query([])?;
    while let Some(r) = rows.next()? {
        let p: String = r.get(0)?;
        if let Some(p) = Platform::parse(&p) {
            found.insert(p, (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?));
        }
    }
    Ok(found)
}

// ------------------------------------------------------------ upload-limit

/// `upload-limit show`, `set` and `clear`: the largest file people may add themselves.
/// The prompt clarifier logins, through the server's own code. Never shows a key.
fn clarifier_logins(a: &Args, format: Format) -> Result<(), Fail> {
    let usage = |text: &str| Fail::Usage(format!("usage: tinker-cli clarifier-logins {text}"));
    let fail = |e: String| {
        if e.starts_with("no ") {
            Fail::Missing(e)
        } else if e.contains(" needs ") || e.contains("must start with") {
            Fail::Usage(e)
        } else {
            Fail::Other(e)
        }
    };
    // The login named, with its address and model as they are used.
    let saved = |name: &str| -> Result<tenkts_server::Clarifier, Fail> {
        open_auth(&accounts_file(a)?)?
            .clarifiers()
            .map_err(fail)?
            .into_iter()
            .find(|c| c.name == name)
            .ok_or_else(|| Fail::Missing(format!("no Jev login named {name}")))
    };
    let endpoint_of = |c: &tenkts_server::Clarifier| {
        if c.endpoint.is_empty() {
            tenkts_server::CLARIFIER_ENDPOINT.to_string()
        } else {
            c.endpoint.clone()
        }
    };
    match (a.command.as_str(), &a.words[..]) {
        ("list", []) => {
            let logins = open_auth(&accounts_file(a)?)?.clarifiers().map_err(fail)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = logins
                        .iter()
                        .map(|c| {
                            json!({ "name": c.name, "enabled": c.enabled, "model": c.model,
                                    "base_url": c.endpoint, "has_api_key": !c.api_key.is_empty(),
                                    "default": c.is_default })
                        })
                        .collect();
                    println!("{}", json!({ "count": list.len(), "clarifier_logins": list }));
                }
                Format::Text => {
                    if logins.is_empty() {
                        println!(
                            "no Jev logins yet: people use the coach's own rules; add one with: tinker-cli clarifier-logins add"
                        );
                    }
                    for c in &logins {
                        println!(
                            "{}{}  {}  model={}  base_url={}  api_key={}",
                            c.name,
                            if c.is_default { " (default)" } else { "" },
                            if c.enabled { "on" } else { "off" },
                            if c.model.is_empty() {
                                tenkts_server::CLARIFIER_MODEL
                            } else {
                                &c.model
                            },
                            endpoint_of(c),
                            if c.api_key.is_empty() { "none" } else { "set" },
                        );
                    }
                }
            }
        }
        ("users", []) => {
            let rows = open_auth(&accounts_file(a)?)?
                .clarifier_assignments()
                .map_err(fail)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = rows
                        .iter()
                        .map(|(e, c)| json!({ "email": e, "clarifier_login": c }))
                        .collect();
                    println!("{}", json!({ "count": list.len(), "users": list }));
                }
                Format::Text => {
                    for (email, login) in rows {
                        println!("{email}  {}", if login.is_empty() { "-" } else { &login });
                    }
                }
            }
        }
        ("add", [name]) => {
            let api_key = api_key(a)?.ok_or_else(|| {
                usage("add <name> --api-key <key>|- [--model <m>] [--base-url <url>]")
            })?;
            let endpoint = a.base_url.clone().unwrap_or_default();
            let model = a.model.clone().unwrap_or_default();
            change(a, format, "clarifier-logins.add", name, |auth| {
                auth.save_clarifier(&tenkts_server::Clarifier {
                    name: name.clone(),
                    endpoint: endpoint.clone(),
                    api_key,
                    model: model.clone(),
                    ..Default::default()
                })
                .map_err(fail)?;
                // Never the key: this goes to the audit log too.
                Ok((
                    json!({ "name": name, "saved": true, "model": model, "base_url": endpoint }),
                    format!("Jev login {name} saved; the people on it get it from their next start or sign-in"),
                ))
            })?;
        }
        ("edit", [name]) => {
            let edit = tenkts_server::ClarifierChange {
                name: a.rename.clone(),
                api_key: api_key(a)?,
                endpoint: a.base_url.clone(),
                model: a.model.clone(),
                enabled: None,
            };
            change(a, format, "clarifier-logins.edit", name, |auth| {
                let c = auth.update_clarifier(name, &edit).map_err(fail)?;
                // What changed, never the key: this goes to the audit log too.
                let mut what = json!({ "name": c.name, "updated": true,
                                       "api_key_changed": edit.api_key.is_some() });
                for (k, v) in [("base_url", &edit.endpoint), ("model", &edit.model)] {
                    if let Some(v) = v {
                        what[k] = json!(v);
                    }
                }
                if c.name != *name {
                    what["renamed_from"] = json!(name);
                }
                Ok((what, format!("Jev login {} updated", c.name)))
            })?
        }
        (cmd @ ("on" | "off"), [name]) => {
            let on = cmd == "on";
            let edit = tenkts_server::ClarifierChange {
                enabled: Some(on),
                ..Default::default()
            };
            change(a, format, &format!("clarifier-logins.{cmd}"), name, |auth| {
                auth.update_clarifier(name, &edit).map_err(fail)?;
                let text = if on {
                    format!("Jev login {name} on: the people on it get it from their next start or sign-in")
                } else {
                    format!("Jev login {name} off: the people on it use the coach's own rules from their next call")
                };
                Ok((json!({ "name": name, "enabled": on }), text))
            })?
        }
        ("remove", [name]) => change(a, format, "clarifier-logins.remove", name, |auth| {
            let moved = auth.remove_clarifier(name).map_err(fail)?;
            let text = if auth.clarifiers().map_err(fail)?.is_empty() {
                format!("Jev login {name} removed; none is left, so people use the coach's own rules")
            } else {
                format!("Jev login {name} removed; {moved} people moved to the default")
            };
            Ok((json!({ "name": name, "removed": true, "users_moved": moved }), text))
        })?,
        ("set-default", [name]) => {
            change(a, format, "clarifier-logins.set-default", name, |auth| {
                auth.set_default_clarifier(name).map_err(fail)?;
                Ok((
                    json!({ "name": name, "default": true }),
                    format!("{name} is now the default Jev login"),
                ))
            })?
        }
        ("assign", [email, name]) => {
            let email = email.trim().to_lowercase();
            change(a, format, "clarifier-logins.assign", &email, |auth| {
                auth.assign_clarifier(&email, name).map_err(fail)?;
                Ok((
                    json!({ "email": email, "clarifier_login": name }),
                    format!("{email} now uses the Jev login {name}"),
                ))
            })?
        }
        ("models", rest) if rest.len() <= 1 => {
            let login = rest.first().map(|name| saved(name)).transpose()?;
            let key = match api_key(a)? {
                Some(k) => k,
                None => login.as_ref().map(|c| c.api_key.clone()).unwrap_or_default(),
            };
            let endpoint = match (&a.base_url, &login) {
                (Some(e), _) if !e.is_empty() => e.trim_end_matches('/').to_string(),
                (None, Some(c)) => endpoint_of(c),
                _ => tenkts_server::CLARIFIER_ENDPOINT.to_string(),
            };
            let names = typesafe_models(&endpoint, &key).map_err(Fail::Other)?;
            match format {
                Format::Json | Format::Jsonl => {
                    let list: Vec<Value> = names
                        .iter()
                        .map(|n| json!({ "id": n, "name": n }))
                        .collect();
                    println!("{}", json!({ "count": list.len(), "models": list }));
                }
                Format::Text => names.iter().for_each(|n| println!("{n}")),
            }
        }
        ("test", [name]) => {
            let c = saved(name)?;
            let model = if c.model.is_empty() {
                tenkts_server::CLARIFIER_MODEL
            } else {
                &c.model
            };
            let names = typesafe_models(&endpoint_of(&c), &c.api_key).map_err(Fail::Other)?;
            let ok = names.iter().any(|n| n == model);
            match format {
                Format::Json | Format::Jsonl => {
                    println!("{}", json!({ "ok": ok, "model": model, "models": names }))
                }
                Format::Text if ok => println!(
                    "the key works and {model} is among its models ({})",
                    names.join(", ")
                ),
                Format::Text => println!(
                    "the key works, but {model} is not among its models: {}",
                    names.join(", ")
                ),
            }
            if !ok {
                return Err(Fail::Other(format!(
                    "{model} is not among the account's models"
                )));
            }
        }
        ("usage", []) => {
            use tenkts_server::auth::clarifier_usage::KEEP_DAYS;
            let days = a.days.unwrap_or(KEEP_DAYS);
            if !(1..=KEEP_DAYS).contains(&days) {
                return Err(Fail::Usage(format!(
                    "--days must be from 1 to {KEEP_DAYS}: that is all that is kept"
                )));
            }
            let lines = open_auth(&accounts_file(a)?)?
                .clarifier_usage(Some(days))
                .map_err(fail)?;
            match format {
                Format::Json | Format::Jsonl => println!(
                    "{}",
                    json!({ "days": days, "count": lines.len(), "usage": lines })
                ),
                Format::Text => {
                    if lines.is_empty() {
                        println!("no clarifier calls in the last {days} days");
                    }
                    for l in &lines {
                        println!(
                            "{}  {}  calls={}  answered={}  input_tokens={}  days={}",
                            l.email, l.login, l.calls, l.answered, l.input_tokens, l.days
                        );
                    }
                }
            }
        }
        ("limits", []) => {
            use tenkts_server::auth::clarifier_usage::{PER_DAY, PER_DAY_KEY, PER_MINUTE, PER_MINUTE_KEY};
            let auth = open_auth(&accounts_file(a)?)?;
            let limits = auth.clarifier_limits();
            let set = |key: &str| auth.clarifier_limit_set_at(key).map(iso);
            match format {
                // `*_set`: when it was set here; null, it is the usual one (`*_usual`).
                Format::Json | Format::Jsonl => println!(
                    "{}",
                    json!({
                        "per_minute": limits.per_minute,
                        "per_minute_set": set(PER_MINUTE_KEY),
                        "per_minute_usual": PER_MINUTE,
                        "per_day": limits.per_day,
                        "per_day_set": set(PER_DAY_KEY),
                        "per_day_usual": PER_DAY,
                    })
                ),
                Format::Text => {
                    let say = |n: u64| {
                        if n == 0 {
                            "no limit".to_string()
                        } else {
                            n.to_string()
                        }
                    };
                    println!("per minute: {}", say(limits.per_minute));
                    println!("per day:    {}", say(limits.per_day));
                }
            }
        }
        ("set-limit", [which, n]) => {
            use tenkts_server::auth::clarifier_usage::{PER_DAY_KEY, PER_MINUTE_KEY};
            let key = match which.as_str() {
                "per-minute" => PER_MINUTE_KEY,
                "per-day" => PER_DAY_KEY,
                _ => return Err(usage("set-limit per-minute|per-day <n>|default")),
            };
            let value = match n.as_str() {
                "default" => None,
                n => Some(n.parse::<u64>().map_err(|_| {
                    usage("set-limit per-minute|per-day <n>|default (a whole number, 0: no limit)")
                })?),
            };
            change(a, format, "clarifier-logins.set-limit", which, |auth| {
                auth.set_clarifier_limit(key, value).map_err(fail)?;
                let now = auth.clarifier_limits();
                let n = if key == PER_MINUTE_KEY {
                    now.per_minute
                } else {
                    now.per_day
                };
                let text = match n {
                    0 => format!("clarifier calls {which}: no limit, from the next call"),
                    n => format!("clarifier calls {which}: at most {n}, from the next call"),
                };
                Ok((json!({ "limit": which, "value": n }), text))
            })?
        }
        _ => {
            return Err(usage(
                "list | add | edit | on | off | remove | set-default | assign | users | models | test | usage | limits | set-limit; see --help",
            ))
        }
    }
    Ok(())
}

/// The model names a TypeSafe account may use (`GET /v1/models`).
fn typesafe_models(endpoint: &str, key: &str) -> Result<Vec<String>, String> {
    if key.is_empty() {
        return Err("a Jev login needs an API key to list its models".into());
    }
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent(concat!("tinker-cli/", env!("CARGO_PKG_VERSION")))
        .build();
    let v: Value = match agent
        .get(&format!("{endpoint}/v1/models"))
        .set("Authorization", &format!("Bearer {key}"))
        .call()
    {
        Ok(r) => r
            .into_json()
            .map_err(|e| format!("{endpoint} did not answer with a list of models: {e}"))?,
        Err(ureq::Error::Status(code, r)) => {
            let body = r.into_string().unwrap_or_default();
            let said = serde_json::from_str::<Value>(&body)
                .ok()
                .and_then(|v| {
                    v["detail"]["message"]
                        .as_str()
                        .or_else(|| v["detail"].as_str())
                        .map(str::to_string)
                })
                .unwrap_or_else(|| body.chars().take(300).collect());
            return Err(format!("TypeSafe refused ({code}): {}", said.trim()));
        }
        Err(e) => return Err(format!("cannot reach {endpoint}: {e}")),
    };
    Ok(v["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().map(str::to_string))
        .collect())
}

fn upload_limit(a: &Args, format: Format) -> Result<(), Fail> {
    use tenkts_store::files::megabytes;
    match (a.command.as_str(), &a.words[..]) {
        ("set", [mb]) => {
            let bytes = match mb
                .trim()
                .trim_end_matches(['M', 'B', 'm', 'b'])
                .trim()
                .parse::<f64>()
            {
                Ok(mb) if mb > 0.0 => (mb * 1048576.0).round() as u64,
                _ => {
                    return Err(Fail::Usage(format!(
                        "\"{mb}\" is not a number of megabytes, e.g. 10"
                    )))
                }
            };
            change(a, format, "upload-limit.set", mb, |auth| {
                auth.set_max_upload(bytes).map_err(Fail::Usage)?;
                Ok((
                    json!({ "max_upload": bytes }),
                    format!("people may now add files up to {}", megabytes(bytes)),
                ))
            })
        }
        ("clear", []) => change(a, format, "upload-limit.clear", "", |auth| {
            let had = auth.clear_max_upload().map_err(Fail::Other)?;
            let text = if had {
                "the upload limit is the server's default again"
            } else {
                "no upload limit was set"
            };
            Ok((json!({ "cleared": had }), text.to_string()))
        }),
        ("show", []) => {
            let db = read_only(a)?;
            let mut found: Option<(u64, i64)> = None;
            if has_table(&db, "server_settings")? {
                let mut q = db.prepare(
                    "SELECT value, set_at FROM server_settings WHERE key = 'max_upload'",
                )?;
                let mut rows = q.query([])?;
                if let Some(r) = rows.next()? {
                    let value: String = r.get(0)?;
                    found = value.parse().ok().map(|b| (b, r.get(1).unwrap_or(0)));
                }
            }
            match (format, found) {
                (Format::Json | Format::Jsonl, Some((bytes, at))) => {
                    println!("{}", json!({ "max_upload": bytes, "set": iso(at) }))
                }
                (Format::Json | Format::Jsonl, None) => {
                    println!("{}", json!({ "max_upload": null, "set": null }))
                }
                (Format::Text, Some((bytes, at))) => {
                    println!("{}  (set {})", megabytes(bytes), iso(at))
                }
                (Format::Text, None) => println!(
                    "not set here: the server's TENKTS_SERVER_MAX_UPLOAD_MB, else 3 MB, applies; set one with: tinker-cli upload-limit set <megabytes>"
                ),
            }
            Ok(())
        }
        _ => Err(Fail::Usage(
            "usage: tinker-cli upload-limit [show] | set <megabytes> | clear".into(),
        )),
    }
}

// ------------------------------------------------------------ invites

/// The one-line summary of a batch, for text.
fn invite_batch_text(b: &Value) -> String {
    let s = |k: &str| b[k].as_str().unwrap_or("").to_string();
    let state = if b["revoked"].is_string() {
        "withdrawn".to_string()
    } else if b["expired"] == true {
        format!("expired {}", &s("expires")[..10])
    } else {
        format!("until {}", &s("expires")[..10])
    };
    let owner = match b["owner"].as_str() {
        Some(o) => format!("  for {o}"),
        None => String::new(),
    };
    format!(
        "#{}  \"{}\"{owner}  {}/{} used  ${} each  {state}  (by {}, {})",
        b["id"],
        s("name"),
        b["used"],
        b["codes"],
        s("credit"),
        s("created_by"),
        &s("created")[..10]
    )
}

/// The file of a new batch, to hand out: a header that says what the codes are, then one per line.
fn invite_file(batch: &Value, codes: &[String]) -> String {
    let s = |k: &str| batch[k].as_str().unwrap_or("").to_string();
    let mut out = format!(
        "# TenKts invites: \"{}\", {} codes\n# Each code: a power-user account with ${} of model credit. It works once, when\n# creating an account, until {}.\n",
        s("name"),
        codes.len(),
        s("credit"),
        &s("expires")[..10]
    );
    if let Some(o) = batch["owner"].as_str() {
        out.push_str(&format!(
            "# For {o}, to pass on to friends.
"
        ));
    }
    for c in codes {
        out.push_str(c);
        out.push('\n');
    }
    out
}

/// `invites list`, `show`, `new`, `revoke` and `revoke-code`.
fn invites(a: &Args, format: Format) -> Result<(), Fail> {
    match a.command.as_str() {
        "new" => {
            let name = a.name.clone().unwrap_or_default();
            let count = a.count.unwrap_or(10);
            let days = a.days.unwrap_or(tenkts_server::auth::invites::DEFAULT_DAYS);
            let credit = match &a.credit {
                Some(t) => tenkts_server::auth::metering::parse_usd(t)
                    .filter(|c| *c >= 0)
                    .ok_or_else(|| {
                        Fail::Usage(format!(
                            "--credit is dollars, like 100 or 12.50, not \"{t}\""
                        ))
                    })?,
                None => tenkts_server::auth::invites::DEFAULT_CREDIT,
            };
            let owner = a.user.clone().unwrap_or_default();
            if name.trim().is_empty() && owner.trim().is_empty() {
                return Err(Fail::Usage(
                    "usage: tinker-cli invites new --name <name> | --user <email> [--count <n>] [--days <n>] [--credit <usd>] [--to <file>]".into(),
                ));
            }
            if count < 1 {
                return Err(Fail::Usage("--count is at least 1".into()));
            }
            // Made before the change, so a file that cannot be written leaves no batch behind.
            let file = match &a.to {
                Some(to) => {
                    let mut options = std::fs::OpenOptions::new();
                    options.write(true).create_new(true);
                    #[cfg(unix)]
                    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                    Some((
                        to.clone(),
                        options.open(to).map_err(|e| {
                            Fail::Other(format!("cannot make {}: {e}", to.display()))
                        })?,
                    ))
                }
                None => None,
            };
            let to = a.to.clone();
            let target = match (name.trim(), owner.trim()) {
                (n, "") => n.to_string(),
                ("", o) => o.to_string(),
                (n, o) => format!("{n} (for {o})"),
            };
            let made = change_hiding(a, format, "invites.new", &target, &["codes"], |auth| {
                let (batch, codes) = auth
                    .create_invites_for(&name, count as usize, days, credit, &actor(), &owner)
                    .map_err(|e| {
                        if e.starts_with("no account") {
                            Fail::Missing(e)
                        } else {
                            Fail::Usage(e)
                        }
                    })?;
                let db = batch.to_json();
                let mut text = invite_file(&db, &codes);
                if let Some((path, mut f)) = file {
                    std::io::Write::write_all(&mut f, invite_file(&db, &codes).as_bytes())
                        .map_err(|e| {
                            Fail::Other(format!(
                                "the batch is made but {} could not be written: {e}",
                                path.display()
                            ))
                        })?;
                    text.push_str(&format!("written to {}\n", path.display()));
                }
                Ok((
                    json!({ "batch": db, "codes": codes, "file": to.as_ref().map(|p| p.display().to_string()) }),
                    text.trim_end().to_string(),
                ))
            });
            if made.is_err() {
                if let Some(to) = &a.to {
                    let _ = std::fs::remove_file(to);
                }
            }
            made
        }
        "revoke" => {
            let [id] = &a.words[..] else {
                return Err(Fail::Usage(
                    "usage: tinker-cli invites revoke <batch id>".into(),
                ));
            };
            let id = number("the batch id", id.trim_start_matches('#'))?;
            change(a, format, "invites.revoke", &id.to_string(), |auth| {
                let unused = auth.revoke_invite_batch(id).map_err(Fail::Missing)?;
                Ok((
                    json!({ "batch": id, "unused": unused }),
                    format!("batch #{id} withdrawn: its {unused} unused codes no longer work"),
                ))
            })
        }
        "revoke-code" => {
            let [code] = &a.words[..] else {
                return Err(Fail::Usage(
                    "usage: tinker-cli invites revoke-code <code>".into(),
                ));
            };
            // The audit log names the code by its last four characters only.
            let ends: String = tenkts_server::auth::invites::normalize(code)
                .map(|c| c[c.len() - 4..].to_string())
                .unwrap_or_default();
            change(a, format, "invites.revoke-code", &ends, |auth| {
                let batch = auth.revoke_invite(code).map_err(Fail::Missing)?;
                Ok((
                    json!({ "batch": batch, "ends": ends }),
                    format!("the code ending {ends} (batch \"{batch}\") no longer works"),
                ))
            })
        }
        "show" => {
            let id = a
                .id
                .ok_or_else(|| Fail::Usage("usage: tinker-cli invites show <batch id>".into()))?;
            let db = read_only(a)?;
            let missing = || Fail::Missing(format!("no invite batch {id}"));
            if !has_table(&db, "invite_batches")? {
                return Err(missing());
            }
            let (batch, codes) = tenkts_server::auth::invites::batch(&db, id)?.ok_or_else(missing)?;
            let batch = batch.to_json();
            let codes: Vec<Value> = codes.iter().map(|c| c.to_json()).collect();
            match format {
                Format::Json | Format::Jsonl => {
                    println!("{}", json!({ "batch": batch, "codes": codes }))
                }
                Format::Text => {
                    println!("{}", invite_batch_text(&batch));
                    for c in &codes {
                        let st = |k: &str| c[k].as_str().unwrap_or("").to_string();
                        let what = if c["used"].is_string() {
                            format!("used by {} on {}", st("used_by"), &st("used")[..10])
                        } else if c["revoked"].is_string() {
                            "withdrawn".into()
                        } else {
                            "unused".into()
                        };
                        println!("  …{}  {what}", st("ends"));
                    }
                }
            }
            Ok(())
        }
        _ => {
            let db = read_only(a)?;
            let batches: Vec<Value> = if has_table(&db, "invite_batches")? {
                tenkts_server::auth::invites::batches(&db, a.user.as_deref())?
                    .iter()
                    .map(|b| b.to_json())
                    .collect()
            } else {
                vec![]
            };
            match format {
                Format::Json | Format::Jsonl => println!("{}", json!({ "batches": batches })),
                Format::Text => {
                    if batches.is_empty() {
                        println!("no invite batches yet; make one with: tinker-cli invites new --name <name>");
                    }
                    for b in &batches {
                        println!("{}", invite_batch_text(b));
                    }
                }
            }
            Ok(())
        }
    }
}

// ------------------------------------------------------------ default-role

/// `default-role show`, `set` and `clear`: the role of a new account.
fn default_role(a: &Args, format: Format) -> Result<(), Fail> {
    match (a.command.as_str(), &a.words[..]) {
        ("set", [word]) => {
            let role = parse_role(word)?;
            change(a, format, "default-role.set", role.key(), |auth| {
                auth.set_default_role(role).map_err(Fail::Other)?;
                Ok((
                    json!({ "default_role": role.key() }),
                    format!(
                        "new accounts are now {} (the very first one is still an administrator)",
                        role.key()
                    ),
                ))
            })
        }
        ("clear", []) => change(a, format, "default-role.clear", "", |auth| {
            let had = auth.clear_default_role().map_err(Fail::Other)?;
            let text = if had {
                "the default role is the server's TENKTS_SERVER_DEFAULT_ROLE (else user) again"
            } else {
                "no default role was set"
            };
            Ok((json!({ "cleared": had }), text.to_string()))
        }),
        ("show", []) => {
            let db = read_only(a)?;
            let mut found: Option<(String, i64)> = None;
            if has_table(&db, "server_settings")? {
                let mut q = db.prepare(
                    "SELECT value, set_at FROM server_settings WHERE key = 'default_role'",
                )?;
                let mut rows = q.query([])?;
                if let Some(r) = rows.next()? {
                    found = Some((r.get(0)?, r.get(1).unwrap_or(0)));
                }
            }
            match (format, found) {
                (Format::Json | Format::Jsonl, Some((role, at))) => {
                    println!("{}", json!({ "default_role": role, "set": iso(at) }))
                }
                (Format::Json | Format::Jsonl, None) => {
                    println!("{}", json!({ "default_role": null, "set": null }))
                }
                (Format::Text, Some((role, at))) => println!("{role}  (set {})", iso(at)),
                (Format::Text, None) => println!(
                    "not set here: the server's TENKTS_SERVER_DEFAULT_ROLE, else user, applies; set one with: tinker-cli default-role set <role>"
                ),
            }
            Ok(())
        }
        _ => Err(Fail::Usage(
            "usage: tinker-cli default-role [show] | set <role> | clear".into(),
        )),
    }
}

// ------------------------------------------------------------ signin

/// `signin show`, `set` and `clear`: sign-in with Google, GitHub and Apple.
fn signin(a: &Args, format: Format) -> Result<(), Fail> {
    use tenkts_server::auth::signin::{SigninChange, NAMES};
    match (a.command.as_str(), &a.words[..]) {
        ("set", [name]) => {
            let apple = name == "apple";
            let client_id = a.client_id.clone().ok_or_else(|| {
                Fail::Usage(if apple {
                    "signin set apple needs --client-id (the Services ID), --team-id and --key-id"
                        .into()
                } else {
                    format!("signin set {name} needs --client-id")
                })
            })?;
            let secret = if apple {
                if a.client_secret.is_some() {
                    return Err(Fail::Usage(
                        "Apple has no client secret: give the .p8 key with --key".into(),
                    ));
                }
                a.key
                    .as_deref()
                    .map(|k| {
                        let read = if k == "-" {
                            let mut text = String::new();
                            std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                                .map(|_| text)
                        } else {
                            std::fs::read_to_string(k)
                        };
                        read.map_err(|e| Fail::Usage(format!("cannot read the key {k}: {e}")))
                    })
                    .transpose()?
            } else {
                if a.key.is_some() || a.team_id.is_some() || a.key_id.is_some() {
                    return Err(Fail::Usage(format!(
                        "--key, --team-id and --key-id are for apple; {name} takes --client-secret"
                    )));
                }
                a.client_secret.as_deref().map(password_word).transpose()?
            };
            let to_set = SigninChange {
                provider: name.clone(),
                client_id: client_id.clone(),
                secret,
                team_id: a.team_id.clone().unwrap_or_default(),
                key_id: a.key_id.clone().unwrap_or_default(),
            };
            change(a, format, "signin.set", name, |auth| {
                let n = auth.set_signin(to_set).map_err(Fail::Usage)?;
                Ok((
                    json!({ "provider": n, "client_id": client_id.trim() }),
                    format!(
                        "people can now sign in with {n}; the browser comes back to TENKTS_SERVER_PUBLIC_URL/v1/auth/callback/{n}"
                    ),
                ))
            })
        }
        ("clear", [name]) => change(a, format, "signin.clear", name, |auth| {
            let had = auth.clear_signin(name).map_err(Fail::Usage)?;
            let text = if had {
                format!("the {name} sign-in set here is forgotten; the server's TENKTS_SERVER_* for it, if any, apply again")
            } else {
                format!("no {name} sign-in was set here")
            };
            Ok((json!({ "provider": name, "cleared": had }), text))
        }),
        ("show", []) => {
            let db = read_only(a)?;
            let table = has_table(&db, "server_settings")?;
            let mut shown = Vec::new();
            for name in NAMES {
                let mut found: Option<(Value, i64)> = None;
                if table {
                    let mut q =
                        db.prepare("SELECT value, set_at FROM server_settings WHERE key = ?1")?;
                    let mut rows = q.query([format!("signin.{name}")])?;
                    if let Some(r) = rows.next()? {
                        let raw: String = r.get(0)?;
                        let v = serde_json::from_str(&raw).unwrap_or(Value::Null);
                        found = Some((v, r.get(1).unwrap_or(0)));
                    }
                }
                // Whether a secret is set, never the secret.
                shown.push(match found {
                    Some((v, at)) => json!({
                        "provider": name, "client_id": v["client_id"], "team_id": v["team_id"],
                        "key_id": v["key_id"],
                        "secret_set": v["secret"].as_str().is_some_and(|p| !p.is_empty()),
                        "set": iso(at),
                    }),
                    None => json!({ "provider": name, "set": null }),
                });
            }
            match format {
                Format::Json | Format::Jsonl => println!("{}", json!({ "signin": shown })),
                Format::Text => {
                    for p in &shown {
                        let name = p["provider"].as_str().unwrap_or("");
                        match p["set"].as_str() {
                            Some(at) => println!(
                                "{name}: client {}{}; set {at}",
                                p["client_id"].as_str().unwrap_or(""),
                                match p["key_id"].as_str() {
                                    Some(k) if !k.is_empty() => format!(
                                        ", team {}, key {k}",
                                        p["team_id"].as_str().unwrap_or("")
                                    ),
                                    _ => String::new(),
                                }
                            ),
                            None => println!(
                                "{name}: not set here; the server's TENKTS_SERVER_* for it, if any, apply"
                            ),
                        }
                    }
                }
            }
            Ok(())
        }
        _ => Err(Fail::Usage(
            "usage: tinker-cli signin [show] | set <google|github|apple> --client-id <id> ... | clear <google|github|apple>".into(),
        )),
    }
}

// ------------------------------------------------------------ mail

/// `mail show`, `set`, `clear` and `test`: the SMTP server the email goes through.
fn mail(a: &Args, format: Format) -> Result<(), Fail> {
    use tenkts_server::mail::Security;
    match (a.command.as_str(), &a.words[..]) {
        ("set", []) => {
            let host = a
                .host
                .clone()
                .ok_or_else(|| Fail::Usage("mail set needs --host; see --help".into()))?;
            let from = a.from.clone().ok_or_else(|| {
                Fail::Usage("mail set needs --from, e.g. \"Tinker <no-reply@example.com>\"".into())
            })?;
            let security = match a.security.as_deref() {
                None => Security::StartTls,
                Some(s) => Security::parse(s).ok_or_else(|| {
                    Fail::Usage(format!("--security is starttls, ssl or none, not \"{s}\""))
                })?,
            };
            let port = a
                .port
                .as_deref()
                .map(|p| {
                    p.trim().parse::<u16>().ok().filter(|p| *p > 0).ok_or_else(|| {
                        Fail::Usage(format!("--port is a port number like 587, not \"{p}\""))
                    })
                })
                .transpose()?;
            let daily_limit = a
                .daily_limit
                .as_deref()
                .map(|n| number("--daily-limit", n))
                .transpose()?;
            let password = a.password.as_deref().map(password_word).transpose()?;
            let target = host.clone();
            let to_set = tenkts_server::auth::smtp::MailChange {
                host,
                port,
                security,
                user: a.smtp_user.clone().unwrap_or_default(),
                password,
                from,
                daily_limit,
            };
            change(a, format, "mail.set", &target, |auth| {
                let s = auth.set_mail_settings(to_set).map_err(Fail::Usage)?;
                Ok((
                    json!({ "host": s.host, "port": s.port, "security": s.security.key(),
                        "user": s.user, "from": s.from, "daily_limit": s.daily_limit }),
                    format!(
                        "email now goes through {}:{} ({}) from {}; try it with: tinker-cli mail test <address>",
                        s.host,
                        s.port,
                        s.security.key(),
                        s.from
                    ),
                ))
            })
        }
        ("clear", []) => change(a, format, "mail.clear", "", |auth| {
            let had = auth.clear_mail_settings().map_err(Fail::Other)?;
            let text = if had {
                "the mail settings are forgotten; the server's TENKTS_SERVER_SMTP_*, if any, apply again"
            } else {
                "no mail settings were set"
            };
            Ok((json!({ "cleared": had }), text.to_string()))
        }),
        ("test", [to]) => {
            let auth = open_auth(&accounts_file(a)?)?;
            let Some(mailer) = auth.mailer() else {
                return Err(Fail::Usage(
                    "no mail settings are set here (tinker-cli mail set); the server's environment is not visible to this command".into(),
                ));
            };
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| Fail::Other(e.to_string()))?;
            let s = mailer.settings();
            runtime.block_on(mailer.check()).map_err(|e| {
                Fail::Other(format!("cannot reach the SMTP server {}:{}: {e}", s.host, s.port))
            })?;
            runtime
                .block_on(mailer.send_notice(
                    to,
                    "A test from your Tinker server",
                    "Your Tinker server can send email: this message came through its SMTP settings.",
                ))
                .map_err(|e| Fail::Other(format!("the SMTP server did not take the message: {e}")))?;
            match format {
                Format::Json | Format::Jsonl => println!("{}", json!({ "to": to, "sent": true })),
                Format::Text => println!("sent a test message to {to}"),
            }
            Ok(())
        }
        ("show", []) => {
            let db = read_only(a)?;
            let mut found: Option<(Value, i64)> = None;
            if has_table(&db, "server_settings")? {
                let mut q =
                    db.prepare("SELECT value, set_at FROM server_settings WHERE key = 'mail'")?;
                let mut rows = q.query([])?;
                if let Some(r) = rows.next()? {
                    let raw: String = r.get(0)?;
                    let v: Value = serde_json::from_str(&raw).unwrap_or(Value::Null);
                    // Whether a password is set, never the password.
                    let shown = json!({
                        "host": v["host"], "port": v["port"], "security": v["security"],
                        "user": v["user"],
                        "password_set": v["password"].as_str().is_some_and(|p| !p.is_empty()),
                        "from": v["from"], "daily_limit": v["daily_limit"],
                    });
                    found = Some((shown, r.get(1).unwrap_or(0)));
                }
            }
            match format {
                Format::Json | Format::Jsonl => println!(
                    "{}",
                    json!({
                        "mail": found.as_ref().map(|(m, _)| m.clone()),
                        "set": found.as_ref().map(|(_, at)| iso(*at)),
                    })
                ),
                Format::Text => match &found {
                    Some((m, at)) => println!(
                        "{}:{} ({}), from {}, {}, at most {} a day each; set {}",
                        m["host"].as_str().unwrap_or(""),
                        m["port"],
                        m["security"].as_str().unwrap_or(""),
                        m["from"].as_str().unwrap_or(""),
                        match m["user"].as_str() {
                            Some(u) if !u.is_empty() => format!("signs in as {u}"),
                            _ => "no sign-in".into(),
                        },
                        m["daily_limit"],
                        iso(*at)
                    ),
                    None => println!(
                        "not set here; the server's TENKTS_SERVER_SMTP_*, if any, apply"
                    ),
                },
            }
            Ok(())
        }
        _ => Err(Fail::Usage(
            "usage: tinker-cli mail [show] | set --host <host> --from <address> ... | clear | test <address>".into(),
        )),
    }
}

// ------------------------------------------------------------ capabilities

/// `capabilities list`, `on` and `off`: what is turned on and off for everyone.
fn capabilities(a: &Args, format: Format) -> Result<(), Fail> {
    use tenkts_server::auth::CAPABILITIES;
    match (a.command.as_str(), &a.words[..]) {
        (word @ ("on" | "off"), [key]) => {
            let Some(c) = CAPABILITIES.iter().find(|c| c.key == key) else {
                let keys: Vec<_> = CAPABILITIES.iter().map(|c| c.key).collect();
                return Err(Fail::Usage(format!(
                    "unknown capability \"{key}\"; they are: {}",
                    keys.join(", ")
                )));
            };
            let on = word == "on";
            change(a, format, &format!("capabilities.{word}"), key, |auth| {
                auth.set_capability(c.key, on).map_err(Fail::Other)?;
                Ok((
                    json!({ "key": c.key, "on": on }),
                    format!("{} is now {word} for everyone", c.label),
                ))
            })
        }
        ("list", []) => {
            let db = read_only(a)?;
            let stored = has_table(&db, "server_settings")?;
            let mut list = Vec::new();
            for c in &CAPABILITIES {
                let mut found: Option<(String, i64)> = None;
                if stored {
                    let mut q =
                        db.prepare("SELECT value, set_at FROM server_settings WHERE key = ?1")?;
                    let mut rows = q.query([format!("capability.{}", c.key)])?;
                    if let Some(r) = rows.next()? {
                        found = Some((r.get(0)?, r.get(1).unwrap_or(0)));
                    }
                }
                list.push(json!({
                    "key": c.key,
                    "label": c.label,
                    "about": c.about,
                    "on": found.as_ref().map_or(true, |(v, _)| v != "off"),
                    "set": found.as_ref().map(|(_, at)| iso(*at)),
                }));
            }
            match format {
                Format::Json | Format::Jsonl => {
                    println!("{}", json!({ "capabilities": list }))
                }
                Format::Text => {
                    for c in &list {
                        println!(
                            "{:<12} {:<4} {}",
                            c["key"].as_str().unwrap_or(""),
                            if c["on"] == true { "on" } else { "off" },
                            c["about"].as_str().unwrap_or("")
                        );
                    }
                }
            }
            Ok(())
        }
        _ => Err(Fail::Usage(
            "usage: tinker-cli capabilities [list] | on <key> | off <key>".into(),
        )),
    }
}

// ------------------------------------------------------------ backups

fn backups(a: &Args, format: Format) -> Result<(), Fail> {
    let file = accounts_file(a)?;
    let dir = backups_dir(&file);
    let print = |what: Value, text: String| match format {
        Format::Json | Format::Jsonl => println!("{what}"),
        Format::Text => println!("{text}"),
    };
    match a.command.as_str() {
        "create" => {
            let path = make_backup(&file, "manual")?;
            let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            print(
                json!({ "backup": path.display().to_string(), "bytes": bytes }),
                format!("backup: {} ({bytes} bytes)", path.display()),
            );
        }
        "export" => {
            let stamp: String = iso(now())
                .chars()
                .filter(|c| !matches!(c, '-' | ':'))
                .collect();
            let name = format!("tinker-{stamp}.sqlite");
            let to_stdout = a.to.as_deref() == Some(Path::new("-"));
            if to_stdout && std::io::stdout().is_terminal() {
                return Err(Fail::Usage(
                    "--to - writes the database to stdout: send it to a file, e.g. > /tmp/tinker.sqlite"
                        .into(),
                ));
            }
            let dest = match &a.to {
                // Made in the service account's own corner, sent, then deleted.
                _ if to_stdout => std::env::temp_dir().join(format!(
                    "tinker-export-{stamp}-{}.sqlite",
                    std::process::id()
                )),
                Some(to) if to.is_dir() => to.join(&name),
                Some(to) => to.clone(),
                None => std::env::temp_dir().join(&name),
            };
            copy_database(&file, &dest)?;
            let bytes = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
            if to_stdout {
                let sent = std::fs::File::open(&dest).and_then(|mut f| {
                    let mut out = std::io::stdout().lock();
                    std::io::copy(&mut f, &mut out)?;
                    std::io::Write::flush(&mut out)
                });
                let _ = std::fs::remove_file(&dest);
                sent.map_err(|e| Fail::Other(format!("cannot write the copy to stdout: {e}")))?;
            }
            let shown = if to_stdout {
                "-".to_string()
            } else {
                dest.display().to_string()
            };
            // Who took a whole copy of the database away is worth knowing.
            let noted = open_auth(&file).and_then(|auth| {
                auth.record_audit(
                    &actor(),
                    "backups.export",
                    &shown,
                    &json!({ "export": shown, "bytes": bytes }).to_string(),
                    "",
                )
                .map_err(Fail::Other)
            });
            if let Err(Fail::Other(e) | Fail::Usage(e) | Fail::Missing(e)) = noted {
                eprintln!(
                    "{}",
                    json!({ "warning": format!("the copy is made but the audit log missed it: {e}") })
                );
            }
            if to_stdout {
                // stdout is the database: what is said goes to stderr.
                eprintln!("{}", json!({ "export": "-", "bytes": bytes }));
                return Ok(());
            }
            // Made through sudo, it belongs to the service account.
            let take = std::env::var("SUDO_USER")
                .ok()
                .filter(|u| !u.is_empty())
                .map(|_| {
                    "\nit belongs to this account, so your own login (scp, FileZilla) cannot read it; for a copy that is yours:\n  sudo -u tenkts tinker-cli backups export --to - > /tmp/tinker.sqlite".to_string()
                })
                .unwrap_or_default();
            print(
                json!({ "export": shown, "bytes": bytes }),
                format!("copy of the database: {shown} ({bytes} bytes){take}"),
            );
        }
        "prune" => {
            let keep = a.keep.unwrap_or(KEEP_BACKUPS);
            let removed = prune(&dir, keep)?;
            let kept = backup_files(&dir).len();
            print(
                json!({ "removed": removed, "kept": kept }),
                format!("{removed} backups deleted, {kept} kept"),
            );
        }
        _ => {
            let mut list = backup_files(&dir);
            list.reverse();
            let list: Vec<Value> = list
                .into_iter()
                .map(|(name, path, bytes, time)| {
                    json!({ "name": name, "path": path.display().to_string(),
                            "bytes": bytes, "time": time, "at": iso(time) })
                })
                .collect();
            match format {
                Format::Json => println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "dir": dir.display().to_string(), "count": list.len(), "backups": list
                    }))
                    .unwrap()
                ),
                Format::Jsonl => list.iter().for_each(|b| println!("{b}")),
                Format::Text => {
                    for b in &list {
                        println!(
                            "{}  {:>12} bytes  {}",
                            b["at"].as_str().unwrap_or(""),
                            b["bytes"],
                            b["name"].as_str().unwrap_or("")
                        );
                    }
                    println!("{} backups in {}", list.len(), dir.display());
                }
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------ error reports

/// The database without write access, safe beside a running server.
fn read_only(a: &Args) -> Result<Connection, Fail> {
    let file = accounts_file(a)?;
    let db = Connection::open_with_flags(
        &file,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| Fail::Other(format!("cannot open {}: {e}", file.display())))?;
    db.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(db)
}

fn has_table(db: &Connection, name: &str) -> Result<bool, Fail> {
    Ok(db.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE name = ?1",
        [name],
        |r| r.get(0),
    )?)
}

/// The error reports' database.
fn open(a: &Args) -> Result<Connection, Fail> {
    let db = read_only(a)?;
    if !has_table(&db, "error_reports")? {
        return Err(Fail::Other(
            "no error_reports table yet: start the current tenkts-server once".into(),
        ));
    }
    Ok(db)
}

/// The WHERE clause (on `error_reports e`) and its values for the filters.
fn filter(a: &Args) -> (String, Vec<Sql>) {
    let mut sql = vec!["1=1".to_string()];
    let mut vals = Vec::<Sql>::new();
    if !a.kinds.is_empty() {
        let marks = vec!["?"; a.kinds.len()].join(",");
        sql.push(format!("e.kind IN ({marks})"));
        vals.extend(a.kinds.iter().cloned().map(Sql::Text));
    }
    if let Some(t) = a.since {
        sql.push("e.received_at >= ?".into());
        vals.push(Sql::Integer(t));
    }
    if let Some(t) = a.until {
        sql.push("e.received_at <= ?".into());
        vals.push(Sql::Integer(t));
    }
    if let Some(n) = a.after_id {
        sql.push("e.id > ?".into());
        vals.push(Sql::Integer(n));
    }
    if let Some(v) = &a.version {
        sql.push("e.app_version = ?".into());
        vals.push(Sql::Text(v.clone()));
    }
    if let Some(u) = &a.user {
        sql.push(
            "(e.user_id = ? OR e.user_id IN (SELECT id FROM users WHERE lower(email) = lower(?)))"
                .into(),
        );
        vals.extend([Sql::Text(u.clone()), Sql::Text(u.clone())]);
    }
    if let Some(s) = &a.search {
        let like = like(s);
        sql.push(
            "(e.message LIKE ? ESCAPE '\\' OR e.stack LIKE ? ESCAPE '\\' OR e.context LIKE ? ESCAPE '\\')"
                .into(),
        );
        vals.extend((0..3).map(|_| Sql::Text(like.clone())));
    }
    (sql.join(" AND "), vals)
}

/// `text` as a LIKE pattern that matches only itself (with `ESCAPE '\\'`).
fn escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// A LIKE pattern for `text` anywhere (with `ESCAPE '\\'`).
fn like(text: &str) -> String {
    format!("%{}%", escape(text))
}

const COLUMNS: &str =
    "e.id, e.received_at, e.kind, e.message, e.stack, e.context, e.app_version, e.os, e.user_id,
    (SELECT email FROM users WHERE id = e.user_id)";

/// One report. `cut` shortens the message and leaves out the stack (the list);
/// `show` passes `None` and gets everything.
fn report(r: &rusqlite::Row, cut: Option<usize>) -> rusqlite::Result<Value> {
    let time: i64 = r.get(1)?;
    let mut message: String = r.get(3)?;
    if let Some(n) = cut {
        if message.chars().count() > n {
            message = message.chars().take(n).collect::<String>() + "…";
        }
    }
    let mut v = json!({
        "id": r.get::<_, i64>(0)?,
        "time": time,
        "at": iso(time),
        "kind": r.get::<_, String>(2)?,
        "message": message,
        "context": r.get::<_, String>(5)?,
        "app_version": r.get::<_, String>(6)?,
        "os": r.get::<_, String>(7)?,
        "user_id": r.get::<_, Option<String>>(8)?,
        "user": r.get::<_, Option<String>>(9)?,
    });
    if cut.is_none() {
        v["stack"] = r.get::<_, String>(4)?.into();
    }
    Ok(v)
}

fn run() -> Result<(), Fail> {
    let a = parse(std::env::args().skip(1).collect())?;
    if a.command == "help" {
        print!("{HELP}");
        return Ok(());
    }
    let format = a.format.unwrap_or(if std::io::stdout().is_terminal() {
        Format::Text
    } else {
        Format::Json
    });
    match (a.thing.as_str(), a.command.as_str()) {
        ("users", "list") => return users_list(&a, format),
        ("users", "set-password") => return set_password(&a, format),
        ("users", "add") => return add_user(&a, format),
        ("users", "set-role") => return set_role(&a, format),
        ("users", "sign-out") => return sign_out(&a, format),
        ("users", "verify") => return verify(&a, format),
        ("users", "delete") => return delete_user(&a, format),
        ("users", _) => return block(&a, format),
        ("model-logins", _) => return model_logins(&a, format),
        ("billing", _) => return billing(&a, format),
        ("clarifier-logins", _) => return clarifier_logins(&a, format),
        ("feedback", _) => return feedback(&a, format),
        ("audit", _) => return audit(&a, format),
        ("backups", _) => return backups(&a, format),
        ("release", _) => return release(&a, format),
        ("upload-limit", _) => return upload_limit(&a, format),
        ("default-role", _) => return default_role(&a, format),
        ("invites", _) => return invites(&a, format),
        ("mail", _) => return mail(&a, format),
        ("signin", _) => return signin(&a, format),
        ("capabilities", _) => return capabilities(&a, format),
        ("pages", _) => return pages(&a, format),
        ("handles", _) => return handles(&a, format),
        ("themes", _) => return themes(&a, format),
        _ => {}
    }
    let db = open(&a)?;
    match a.command.as_str() {
        "show" => {
            let id =
                a.id.ok_or_else(|| Fail::Usage("show needs a report id".into()))?;
            let found = db
                .query_row(
                    &format!("SELECT {COLUMNS} FROM error_reports e WHERE e.id = ?"),
                    [id],
                    |r| report(r, None),
                )
                .map_err(|e| match e {
                    rusqlite::Error::QueryReturnedNoRows => {
                        Fail::Missing(format!("no report {id}"))
                    }
                    e => e.into(),
                })?;
            print_one(&found, format);
        }
        "summary" => summary(&db, &a, format)?,
        _ => list(&db, &a, format)?,
    }
    Ok(())
}

fn list(db: &Connection, a: &Args, format: Format) -> Result<(), Fail> {
    let (clause, vals) = filter(a);
    let total: i64 = db.query_row(
        &format!("SELECT COUNT(*) FROM error_reports e WHERE {clause}"),
        params_from_iter(vals.iter()),
        |r| r.get(0),
    )?;
    let limit = a.limit.unwrap_or(50);
    let order = if a.oldest { "ASC" } else { "DESC" };
    let mut sql =
        format!("SELECT {COLUMNS} FROM error_reports e WHERE {clause} ORDER BY e.id {order}");
    if limit > 0 {
        sql += &format!(" LIMIT {limit}");
    }
    // The list leaves out stacks; a full message is asked for with --full.
    let cut = if a.full { Some(usize::MAX) } else { Some(200) };
    let errors: Vec<Value> = db
        .prepare(&sql)?
        .query_map(params_from_iter(vals.iter()), |r| report(r, cut))?
        .collect::<Result<_, _>>()?;
    match format {
        Format::Json => println!(
            "{}",
            serde_json::to_string_pretty(
                &json!({ "total": total, "count": errors.len(), "errors": errors })
            )
            .unwrap()
        ),
        Format::Jsonl => errors.iter().for_each(|e| println!("{e}")),
        Format::Text => {
            for e in &errors {
                let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
                println!(
                    "#{:<5} {} {:<8} v{:<7} {}",
                    e["id"],
                    s("at"),
                    s("kind"),
                    s("app_version"),
                    s("message").replace('\n', " ")
                );
            }
            println!("{} of {total} matching reports", errors.len());
        }
    }
    Ok(())
}

fn group(db: &Connection, clause: &str, vals: &[Sql], column: &str) -> Result<Vec<Value>, Fail> {
    let sql = format!(
        "SELECT {column}, COUNT(*) FROM error_reports e WHERE {clause} GROUP BY 1 ORDER BY 2 DESC, 1 LIMIT 20"
    );
    Ok(db
        .prepare(&sql)?
        .query_map(params_from_iter(vals.iter()), |r| {
            Ok(json!({ "value": r.get::<_, String>(0)?, "count": r.get::<_, i64>(1)? }))
        })?
        .collect::<Result<_, _>>()?)
}

fn summary(db: &Connection, a: &Args, format: Format) -> Result<(), Fail> {
    let (clause, vals) = filter(a);
    let (total, first, last): (i64, Option<i64>, Option<i64>) = db.query_row(
        &format!(
            "SELECT COUNT(*), MIN(e.received_at), MAX(e.received_at) FROM error_reports e WHERE {clause}"
        ),
        params_from_iter(vals.iter()),
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let last_24h: i64 = db.query_row(
        &format!("SELECT COUNT(*) FROM error_reports e WHERE {clause} AND e.received_at >= ?"),
        params_from_iter(vals.iter().cloned().chain([Sql::Integer(now() - 86400)])),
        |r| r.get(0),
    )?;
    // The same error is one line, however often it came.
    let top: Vec<Value> = db
        .prepare(&format!(
            "SELECT e.kind, substr(e.message, 1, 200), COUNT(*), MIN(e.id), MAX(e.id),
                    MIN(e.received_at), MAX(e.received_at)
             FROM error_reports e WHERE {clause} GROUP BY 1, 2 ORDER BY 3 DESC, 7 DESC LIMIT 15"
        ))?
        .query_map(params_from_iter(vals.iter()), |r| {
            Ok(json!({
                "kind": r.get::<_, String>(0)?,
                "message": r.get::<_, String>(1)?,
                "count": r.get::<_, i64>(2)?,
                "first_id": r.get::<_, i64>(3)?,
                "last_id": r.get::<_, i64>(4)?,
                "first": iso(r.get(5)?),
                "last": iso(r.get(6)?),
            }))
        })?
        .collect::<Result<_, _>>()?;
    let out = json!({
        "total": total,
        "last_24h": last_24h,
        "first": first.map(iso),
        "last": last.map(iso),
        "by_kind": group(db, &clause, &vals, "e.kind")?,
        "by_version": group(db, &clause, &vals, "e.app_version")?,
        "top": top,
    });
    match format {
        Format::Json | Format::Jsonl => {
            println!("{}", serde_json::to_string_pretty(&out).unwrap())
        }
        Format::Text => {
            println!(
                "{total} reports ({last_24h} in the last 24h), {} to {}",
                out["first"].as_str().unwrap_or("-"),
                out["last"].as_str().unwrap_or("-")
            );
            for (title, key) in [("by kind", "by_kind"), ("by version", "by_version")] {
                println!("\n{title}:");
                for g in out[key].as_array().into_iter().flatten() {
                    println!("  {:>6}  {}", g["count"], g["value"].as_str().unwrap_or(""));
                }
            }
            println!("\nmost frequent:");
            for t in &top {
                println!(
                    "  {:>6}  {:<8} {}  (ids {}..{}, last {})",
                    t["count"],
                    t["kind"].as_str().unwrap_or(""),
                    t["message"].as_str().unwrap_or("").replace('\n', " "),
                    t["first_id"],
                    t["last_id"],
                    t["last"].as_str().unwrap_or("")
                );
            }
        }
    }
    Ok(())
}

fn print_one(v: &Value, format: Format) {
    match format {
        Format::Json => println!("{}", serde_json::to_string_pretty(v).unwrap()),
        Format::Jsonl => println!("{v}"),
        Format::Text => {
            let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
            println!(
                "#{}  {}  {}  v{}  {}",
                v["id"],
                s("at"),
                s("kind"),
                s("app_version"),
                s("os")
            );
            println!(
                "user: {}",
                v["user"]
                    .as_str()
                    .or(v["user_id"].as_str())
                    .unwrap_or("(signed out)")
            );
            if !s("context").is_empty() {
                println!("context: {}", s("context"));
            }
            println!("\n{}", s("message"));
            if !s("stack").is_empty() {
                println!("\n{}", s("stack"));
            }
        }
    }
}
