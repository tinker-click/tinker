//! Parsers for the nginx logs and the journal lines the TUI shows. They only
//! read text, so they are tested without a server.

/// One request from nginx's access log ("combined" format).
#[derive(Debug, PartialEq)]
pub struct Visit {
    /// As nginx writes it: `21/Oct/2026:15:41:54 +0000`.
    pub time: String,
    pub ip: String,
    /// `GET / HTTP/2.0`.
    pub request: String,
    pub status: u16,
    pub referrer: String,
    pub agent: String,
}

impl Visit {
    /// `21 Oct 15:41:54`.
    pub fn short_time(&self) -> String {
        let (date, rest) = self.time.split_once(':').unwrap_or((&self.time, ""));
        let hms = rest.split(' ').next().unwrap_or("");
        let mut d = date.split('/');
        match (d.next(), d.next()) {
            (Some(day), Some(mon)) => format!("{day} {mon} {hms}"),
            _ => self.time.clone(),
        }
    }

    /// The day, `21/Oct/2026`.
    fn day(&self) -> &str {
        self.time.split(':').next().unwrap_or("")
    }

    fn method_path(&self) -> (&str, &str) {
        let mut p = self.request.split(' ');
        (p.next().unwrap_or(""), p.next().unwrap_or(""))
    }
}

pub fn parse_access(line: &str) -> Option<Visit> {
    let (ip, rest) = line.split_once(' ')?;
    let t0 = rest.find('[')?;
    let t1 = rest.find(']')?;
    let time = rest.get(t0 + 1..t1)?.to_string();
    // nginx escapes a quote inside a field, so splitting on '"' is safe.
    let mut q = rest.get(t1 + 1..)?.split('"');
    q.next()?;
    let request = q.next()?.to_string();
    let status = q.next()?.split_whitespace().next()?.parse().ok()?;
    let referrer = q.next()?.to_string();
    q.next()?;
    let agent = q.next().unwrap_or("").to_string();
    Some(Visit {
        time,
        ip: ip.to_string(),
        request,
        status,
        referrer,
        agent,
    })
}

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub requests: usize,
    pub visitors: usize,
    pub page_loads: usize,
    pub signups: usize,
    pub client_errors: usize,
    pub server_errors: usize,
}

/// What happened on `today` (`21/Oct/2026`).
pub fn summarise(visits: &[Visit], today: &str) -> Summary {
    let mut s = Summary::default();
    let mut ips = std::collections::HashSet::new();
    for v in visits.iter().filter(|v| v.day() == today) {
        s.requests += 1;
        ips.insert(v.ip.as_str());
        match (v.method_path(), v.status) {
            (("GET", "/"), 200) => s.page_loads += 1,
            // The form's address: only a name now, tinker-subscribe answers it.
            (("POST", "/subscribe.php"), _) => s.signups += 1,
            _ => {}
        }
        match v.status {
            400..=499 => s.client_errors += 1,
            500..=599 => s.server_errors += 1,
            _ => {}
        }
    }
    s.visitors = ips.len();
    s
}

/// A line of the error list: nginx's error log, the journal of a Python service
/// or a failed pull.
#[derive(Debug, PartialEq)]
pub struct Entry {
    /// `2026-10-21 13:55:36`, so entries sort as text.
    pub when: String,
    pub source: &'static str,
    pub text: String,
}

/// A line of nginx's error log, when it is about the site on `domain` (the log
/// is shared with the app on app.<domain>).
pub fn parse_nginx_error(line: &str, domain: &str) -> Option<Entry> {
    let server = line
        .split_once("server: ")
        .map(|(_, rest)| rest.split(',').next().unwrap_or("").trim());
    let ours = server.is_some_and(|s| s == domain || s.strip_prefix("www.") == Some(domain))
        || line.contains(&format!("/live/{domain}/"));
    if !ours || line.len() < 20 {
        return None;
    }
    Some(Entry {
        when: line.get(..19)?.replace('/', "-"),
        source: "nginx",
        text: without_ids(line.get(20..)?),
    })
}

/// `[error] 27687#27687: *10183 access forbidden` -> `[error] access forbidden`.
fn without_ids(text: &str) -> String {
    let Some((level, rest)) = text.split_once("] ") else {
        return text.to_string();
    };
    let mut words = rest.splitn(3, ' ');
    let (a, b) = (words.next().unwrap_or(""), words.next().unwrap_or(""));
    let tail = words.next().unwrap_or("");
    let is_pid = a.ends_with(':') && a.contains('#');
    match (is_pid, b.starts_with('*')) {
        (true, true) => format!("{level}] {tail}"),
        (true, false) => format!("{level}] {b} {tail}").trim_end().to_string(),
        _ => text.to_string(),
    }
}

/// A line of `journalctl -o short-iso`: `2026-10-21T13:53:17+0000 host unit[1]: text`.
pub fn parse_journal(line: &str, source: &'static str) -> Option<Entry> {
    let b = line.as_bytes();
    if b.len() < 20 || b[10] != b'T' || !b[0].is_ascii_digit() {
        return None;
    }
    let mut parts = line.splitn(3, ' ');
    let when = parts.next()?.get(..19)?.replace('T', " ");
    parts.next()?;
    Some(Entry {
        when,
        source,
        text: parts.next()?.to_string(),
    })
}

/// A pull that went wrong leaves git's message in the journal at info level.
pub fn looks_like_failure(text: &str) -> bool {
    let t = text.to_lowercase();
    ["fatal", "error", "failed", "denied", "could not"]
        .iter()
        .any(|w| t.contains(w))
}

/// A Python service writes everything to stderr, which the journal files at info
/// level, so a problem shows by the level that starts its message
/// (`python3[1]: ERROR oops`), or by systemd saying the service failed.
pub fn is_service_problem(text: &str) -> bool {
    let message = text.split_once(": ").map_or(text, |(_, m)| m);
    ["WARNING", "ERROR", "CRITICAL", "Traceback"]
        .iter()
        .any(|l| message.starts_with(l))
        || text.contains("Failed with result")
}

#[cfg(test)]
mod tests {
    use super::*;

    const GET: &str = r#"203.0.113.7 - - [21/Oct/2026:15:41:54 +0000] "GET / HTTP/2.0" 200 1691 "-" "curl/8.18.0""#;
    const POST: &str = r#"1.2.3.4 - - [21/Oct/2026:16:00:00 +0000] "POST /subscribe.php HTTP/2.0" 303 0 "https://tinker.click/" "Mozilla/5.0 (X11)""#;

    #[test]
    fn access_line_is_split() {
        let v = parse_access(GET).unwrap();
        assert_eq!(v.ip, "203.0.113.7");
        assert_eq!(v.request, "GET / HTTP/2.0");
        assert_eq!(v.status, 200);
        assert_eq!(v.agent, "curl/8.18.0");
        assert_eq!(v.short_time(), "21 Oct 15:41:54");
        assert_eq!(
            parse_access(POST).unwrap().referrer,
            "https://tinker.click/"
        );
        assert!(parse_access("garbage").is_none());
    }

    #[test]
    fn summary_counts_one_day() {
        let mut visits = vec![parse_access(GET).unwrap(), parse_access(POST).unwrap()];
        visits.push(parse_access(&GET.replace("21/Oct", "20/Oct")).unwrap());
        visits.push(parse_access(&GET.replace("200 1691", "404 0")).unwrap());
        let s = summarise(&visits, "21/Oct/2026");
        assert_eq!(
            s,
            Summary {
                requests: 3,
                visitors: 2,
                page_loads: 1,
                signups: 1,
                client_errors: 1,
                server_errors: 0
            }
        );
    }

    #[test]
    fn nginx_errors_only_for_this_site() {
        let ours = r#"2026/10/21 13:55:36 [error] 27687#27687: *1 access forbidden by rule, client: 1.2.3.4, server: tinker.click, request: "GET /.htaccess HTTP/2.0", host: "tinker.click""#;
        let app = ours.replace("server: tinker.click", "server: app.tinker.click");
        let e = parse_nginx_error(ours, "tinker.click").unwrap();
        assert_eq!(e.when, "2026-10-21 13:55:36");
        assert!(e.text.starts_with("[error] access forbidden by rule"));
        assert!(parse_nginx_error(&app, "tinker.click").is_none());
        let stage = ours.replace("server: tinker.click", "server: stage.example.com");
        assert!(parse_nginx_error(&stage, "tinker.click").is_none());
        assert!(parse_nginx_error(&stage, "stage.example.com").is_some());
    }

    #[test]
    fn journal_lines() {
        let l = "2026-10-21T13:53:17+0000 tinker-server python3[1]: WARNING oops";
        let e = parse_journal(l, "pages").unwrap();
        assert_eq!(e.when, "2026-10-21 13:53:17");
        assert_eq!(e.text, "python3[1]: WARNING oops");
        assert!(parse_journal("-- No entries --", "pages").is_none());
        assert!(looks_like_failure("fatal: could not read from remote"));
        assert!(!looks_like_failure("HEAD is now at 9ebb486"));
    }

    #[test]
    fn service_problems() {
        assert!(is_service_problem(
            "python3[1]: ERROR mautic did not answer"
        ));
        assert!(is_service_problem("python3[1]: WARNING slow"));
        assert!(is_service_problem(
            "python3[1]: Traceback (most recent call last):"
        ));
        assert!(is_service_problem(
            "systemd[1]: tinker-pages.service: Failed with result 'exit-code'."
        ));
        // A request is not a problem, whatever its address says.
        assert!(!is_service_problem(
            r#"python3[1]: INFO 1.2.3.4 "GET /ERROR HTTP/1.1" 404 -"#
        ));
        assert!(!is_service_problem(
            "systemd[1]: Started tinker-pages.service."
        ));
    }
}
