//! GitHub, as far as its own program `gh` reaches, and that is nearly everything: what there is, and what one can do
//! with it. Whatever was seen once is there at once the next time, and is renewed while one looks at it.

use std::{
    cell::Cell,
    path::PathBuf,
    sync::{mpsc, Mutex, OnceLock},
    time::{Duration, Instant},
};

use serde_json::{json, Value};

use crate::{
    kit,
    apps::{App, Reply, Say},
    draw::{entry, mark, tool, tools, Pen, TOOLS},
    keys::{Code, ALT, CTRL, SHIFT},
    kit::{ago, cache, count, keep, name_of, on_path, run, Later, Pics},
    motion::{out, R},
    page::{marks, span, wrap, Block, Key, Page, Span, GOES},
    theme::*,
    viewer::Wake,
};

// where one can be ----------------------------------------------------------------------------------------------------
#[derive(Clone, PartialEq, Debug)]
enum Place {
    Home,
    Notes,
    Stars,
    Person(String),
    Repos(String),
    Repo(String),
    Files(String, String, String), // repository, branch, folder
    File(String, String, String),
    Issues(String, bool, bool), // pull requests?, closed?
    Issue(String, i64),
    Diff(String, i64),
    Commits(String, String),
    Commit(String, String),
    Branches(String),
    Releases(String),
    Runs(String),
    Run(String, i64),
    Search(String, u8), // 0 repositories, 1 people, 2 issues and pull requests, 3 code
}
/// What one can do, apart from looking.
#[derive(Clone, PartialEq, Debug)]
enum Deed {
    Star(String, bool),
    Follow(String, bool),
    Fork(String),
    Clone(String),
    Read(String), // one note, or all
    Comment(String, i64),
    Close(String, i64, bool),
    Merge(String, i64, &'static str),
    Review(String, i64, &'static str),
    Like(String, i64),
    NewIssue(String),
    NewPull(String, String, String), // from, into
    NewRepo,
    Again(String, i64),
    Stop(String, i64),
    Edit(String, String, String),
    Copy(String),
}
#[derive(Clone, PartialEq, Debug)]
enum Go {
    To(Place),
    Web(String),
    Do(Deed),
    SignIn,
    None,
}

type Got = (Place, Result<(Vec<Block>, Vec<Go>, String), String>, bool);

/// What writes a page: blocks, and where they lead.
#[derive(Default)]
struct Pen1 {
    v: Vec<Block>,
    go: Vec<Go>,
    web: String,
}
impl Pen1 {
    fn to(&mut self, g: Go) -> usize {
        self.go.push(g);
        self.go.len() - 1
    }
    fn keys(&mut self, k: Vec<(String, Go, bool)>) {
        let k = k.into_iter().map(|(t, g, on)| Key(t, self.to(g), on)).collect();
        self.v.push(Block::Keys(k));
    }
    fn row(&mut self, sign: &'static str, pic: String, name: String, line: String, right: String, g: Go) {
        let go = self.to(g);
        self.v.push(Block::Row { sign, pic, name, line, right, go });
    }
    fn none(&mut self, t: &str) {
        self.v.push(Block::Gap(10));
        self.v.push(Block::Text(vec![span(t, 4)], 0));
    }
    fn words(&mut self, t: &str, repo: &str, branch: &str, dir: &str) {
        let (go, v) = (&mut self.go, &mut self.v);
        v.extend(marks(t, &mut |u| {
            go.push(lead(u, repo, branch, dir));
            go.len() - 1
        }, &|u| picture(u, repo, branch, dir)));
    }
}
/// Where an address leads: as far as possible it stays in here.
fn lead(u: &str, repo: &str, branch: &str, dir: &str) -> Go {
    let clean = |u: &str| u.split(['#', '?']).next().unwrap_or("").trim_end_matches('/').to_string();
    if let Some(p) = u.strip_prefix("https://github.com/").or(u.strip_prefix("http://github.com/")) {
        let p = clean(p);
        let s: Vec<&str> = p.split('/').collect();
        let full = || format!("{}/{}", s[0], s[1]);
        let n = || s.get(3).and_then(|n| n.parse().ok());
        const OWN: [&str; 10] = ["features", "settings", "topics", "marketplace", "sponsors", "orgs", "apps", "login", "about", "notifications"];
        return match (s.len(), s.get(2)) {
            _ if OWN.contains(&s[0]) => Go::Web(u.into()),
            (1, _) if !s[0].is_empty() => Go::To(Place::Person(s[0].into())),
            (2, _) => Go::To(Place::Repo(full())),
            (4, Some(&"issues" | &"pull")) if n().is_some() => Go::To(Place::Issue(full(), n().unwrap())),
            (4, Some(&"commit")) => Go::To(Place::Commit(full(), s[3].into())),
            (3, Some(&"issues")) => Go::To(Place::Issues(full(), false, false)),
            (3, Some(&"pulls")) => Go::To(Place::Issues(full(), true, false)),
            (3, Some(&"releases")) => Go::To(Place::Releases(full())),
            (5.., Some(&"blob")) => Go::To(Place::File(full(), s[3].into(), s[4..].join("/"))),
            (4.., Some(&"tree")) => Go::To(Place::Files(full(), s[3].into(), s[4..].join("/"))),
            _ => Go::Web(u.into()),
        };
    }
    if u.contains("://") || u.starts_with("mailto:") {
        return Go::Web(u.into());
    }
    if u.starts_with('#') || u.is_empty() || repo.is_empty() {
        return Go::None;
    }
    Go::To(Place::File(repo.into(), branch.into(), beside(&clean(u), dir)))
}
fn beside(u: &str, dir: &str) -> String {
    let mut at: Vec<&str> = if u.starts_with('/') { vec![] } else { dir.split('/').filter(|s| !s.is_empty()).collect() };
    for s in u.split('/') {
        match s {
            "" | "." => {}
            ".." => _ = at.pop(),
            s => at.push(s),
        }
    }
    at.join("/")
}
/// Pictures in a repository are fetched by `gh`, as private ones need it.
fn picture(u: &str, repo: &str, branch: &str, dir: &str) -> String {
    let u = u.split("#gh-").next().unwrap_or(u);
    if let Some(p) = u.strip_prefix("https://github.com/") {
        let s: Vec<&str> = p.splitn(5, '/').collect();
        if s.len() == 5 && matches!(s[2], "blob" | "raw") {
            return format!("gh:repos/{}/{}/contents/{}?ref={}", s[0], s[1], s[4].split('?').next().unwrap_or(""), s[3]);
        }
    }
    if u.contains("://") || repo.is_empty() {
        return u.into();
    }
    format!("gh:repos/{repo}/contents/{}?ref={}", part(&beside(u.split('?').next().unwrap_or(u), dir)), part(branch))
}
/// As a part of an address.
fn part(t: &str) -> String {
    t.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

// asking --------------------------------------------------------------------------------------------------------------
fn api(path: &str) -> Result<Value, String> {
    let b = run("gh", &["api", path], None).map_err(plainly)?;
    serde_json::from_slice(&b).map_err(|_| "GitHub answered with something odd".into())
}
fn text(path: &str) -> Result<Value, String> {
    run("gh", &["api", path, "-H", "Accept: application/vnd.github.raw"], None).map(|b| Value::String(String::from_utf8_lossy(&b).into())).map_err(plainly)
}
fn graph(q: &str, who: &str) -> Result<Value, String> {
    let (q, who) = (format!("query={q}"), format!("who={who}"));
    let a = ["api", "graphql", "-f", &q, "-f", &who];
    let b = run("gh", &a[..if who.len() > 4 { 6 } else { 4 }], None).map_err(plainly)?;
    serde_json::from_slice::<Value>(&b).map(|mut v| v["data"].take()).map_err(|e| e.to_string())
}
fn plainly(e: String) -> String {
    if e.contains("is missing") {
        return "GitHub's own program gh is not on this machine".into();
    }
    if e.contains("gh auth login") || e.contains("HTTP 401") || e.contains("GH_TOKEN") {
        return SIGNED_OUT.into();
    }
    if e.contains("error connecting") || e.contains("no such host") || e.contains("dial tcp") {
        return "GitHub cannot be reached right now".into();
    }
    if e.contains("HTTP 404") {
        return "That is not there, or not for you".into();
    }
    e.trim_start_matches("gh: ").to_string()
}
const SIGNED_OUT: &str = "Nobody is signed in to GitHub here";
/// Several at the same time; what does not come is nothing.
fn all<const N: usize>(asks: [(&str, bool); N]) -> [Result<Value, String>; N] {
    std::thread::scope(|s| asks.map(|(p, raw)| s.spawn(move || if raw { text(p) } else { api(p) })).map(|h| h.join().unwrap_or(Err("".into()))))
}
fn send(how: &str, path: &str, body: Value) -> Result<(), String> {
    run("gh", &["api", "-X", how, path, "--input", "-"], Some(body.to_string().as_bytes())).map(|_| ()).map_err(plainly)
}

const PERSON: &str = "login avatarUrl url repositories(first:30,orderBy:{field:PUSHED_AT,direction:DESC},ownerAffiliations:OWNER){totalCount nodes{nameWithOwner description isPrivate isFork stargazerCount pushedAt primaryLanguage{name}}} ... on User{name bio company location followers{totalCount} following{totalCount} viewerIsFollowing isViewer contributionsCollection{contributionCalendar{totalContributions weeks{contributionDays{contributionLevel}}}}} ... on Organization{name description location}";

/// Everything a page needs, as it came.
fn ask(p: &Place) -> Result<Value, String> {
    let many = |v: Result<Value, String>| v.map(|v| json!({ "all": v }));
    Ok(match p {
        Place::Home => {
            let (me, notes) = std::thread::scope(|s| {
                let n = s.spawn(|| api("notifications?per_page=50"));
                (graph(&format!("query{{viewer{{... on RepositoryOwner{{{PERSON}}}}}}}"), ""), n.join().unwrap_or(Err("".into())))
            });
            json!({ "who": me?["viewer"], "notes": notes.unwrap_or_default() })
        }
        Place::Person(w) => json!({ "who": graph(&format!("query($who:String!){{repositoryOwner(login:$who){{{PERSON}}}}}"), w)?["repositoryOwner"] }),
        Place::Notes => many(api("notifications?per_page=50&all=true"))?,
        Place::Stars => many(api("user/starred?per_page=60"))?,
        Place::Repos(w) if w.is_empty() => many(api("user/repos?per_page=100&sort=pushed"))?,
        Place::Repos(w) => many(api(&format!("users/{w}/repos?per_page=100&sort=pushed")))?,
        Place::Repo(r) => {
            let (a, b, c, d) = (format!("repos/{r}"), format!("repos/{r}/readme"), format!("repos/{r}/contents/"), format!("user/starred/{r}"));
            let [repo, readme, files, star] = all([(&a, false), (&b, true), (&c, false), (&d, true)]);
            json!({ "repo": repo?, "readme": readme.unwrap_or_default(), "files": files.unwrap_or_default(), "star": star.is_ok() })
        }
        Place::Files(r, b, d) => many(api(&format!("repos/{r}/contents/{}?ref={}", part(d), part(b))))?,
        Place::File(r, b, f) => {
            let at = format!("repos/{r}/contents/{}?ref={}", part(f), part(b));
            if is_picture(f) { json!({ "picture": true }) } else {
                // a folder answers with a list
                let v = text(&at)?;
                match v.as_str().filter(|t| t.starts_with("[{\"name\"")).and_then(|t| serde_json::from_str::<Value>(t).ok()) {
                    Some(l) => json!({ "all": l }),
                    None => json!({ "text": v }),
                }
            }
        }
        Place::Issues(r, pulls, closed) => {
            let state = if *closed { "closed" } else { "open" };
            many(api(&if *pulls { format!("repos/{r}/pulls?state={state}&per_page=60") } else { format!("repos/{r}/issues?state={state}&per_page=80") }))?
        }
        Place::Issue(r, n) => {
            let (a, b, c, d) = (format!("repos/{r}/issues/{n}"), format!("repos/{r}/issues/{n}/comments?per_page=100"), format!("repos/{r}/pulls/{n}"), format!("repos/{r}/pulls/{n}/reviews?per_page=60"));
            let [one, said, pull, reviews] = all([(&a, false), (&b, false), (&c, false), (&d, false)]);
            let pull = pull.unwrap_or_default();
            let runs = pull["head"]["sha"].as_str().and_then(|s| api(&format!("repos/{r}/commits/{s}/check-runs?per_page=60")).ok()).unwrap_or_default();
            json!({ "one": one?, "said": said.unwrap_or_default(), "pull": pull, "reviews": reviews.unwrap_or_default(), "runs": runs["check_runs"] })
        }
        Place::Diff(r, n) => many(api(&format!("repos/{r}/pulls/{n}/files?per_page=100")))?,
        Place::Commits(r, b) => many(api(&format!("repos/{r}/commits?per_page=60{}", if b.is_empty() { String::new() } else { format!("&sha={}", part(b)) })))?,
        Place::Commit(r, s) => api(&format!("repos/{r}/commits/{s}"))?,
        Place::Branches(r) => {
            let (a, b) = (format!("repos/{r}/branches?per_page=100"), format!("repos/{r}"));
            let [all, repo] = all([(&a, false), (&b, false)]);
            json!({ "all": all?, "main": repo?["default_branch"] })
        }
        Place::Releases(r) => many(api(&format!("repos/{r}/releases?per_page=30")))?,
        Place::Runs(r) => many(api(&format!("repos/{r}/actions/runs?per_page=50")))?,
        Place::Run(r, n) => {
            let (a, b) = (format!("repos/{r}/actions/runs/{n}"), format!("repos/{r}/actions/runs/{n}/jobs?per_page=60"));
            let [run, jobs] = all([(&a, false), (&b, false)]);
            json!({ "run": run?, "jobs": jobs?["jobs"] })
        }
        Place::Search(t, k) => {
            let q = part(t).replace('/', "%2F");
            api(&format!("search/{}?q={q}&per_page=50", ["repositories", "users", "issues", "code"][*k as usize % 4]))?
        }
    })
}
pub fn is_picture(f: &str) -> bool {
    let f = f.to_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".bmp"].iter().any(|e| f.ends_with(e))
}

// what a page says ----------------------------------------------------------------------------------------------------
fn s(v: &Value, at: &str) -> String {
    kit::bare(v.pointer(at).and_then(Value::as_str).unwrap_or(""))
}
fn n(v: &Value, at: &str) -> i64 {
    v.pointer(at).and_then(Value::as_i64).unwrap_or(0)
}
fn yes(v: &Value, at: &str) -> bool {
    v.pointer(at).and_then(Value::as_bool).unwrap_or(false)
}
fn list<'a>(v: &'a Value, at: &str) -> &'a [Value] {
    v.pointer(at).and_then(Value::as_array).map_or(&[], |v| v.as_slice())
}
fn face(u: &str) -> String {
    if u.is_empty() { String::new() } else { format!("{u}{}s=120", if u.contains('?') { '&' } else { '?' }) }
}
fn one_line(t: &str) -> String {
    t.lines().next().unwrap_or("").trim().into()
}
fn join(v: &[String]) -> String {
    v.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("  ")
}
pub fn days(v: &Value) -> Option<(Vec<u8>, i64)> {
    let c = v.pointer("/contributionsCollection/contributionCalendar")?;
    let d: Vec<u8> = list(c, "/weeks")
        .iter()
        .flat_map(|w| list(w, "/contributionDays"))
        .map(|d| match d["contributionLevel"].as_str() {
            Some("FIRST_QUARTILE") => 1,
            Some("SECOND_QUARTILE") => 2,
            Some("THIRD_QUARTILE") => 3,
            Some("FOURTH_QUARTILE") => 4,
            _ => 0,
        })
        .collect();
    (!d.is_empty()).then(|| (d, n(c, "/totalContributions")))
}
/// The sides of a repository.
fn sides(p: &mut Pen1, r: &str, now: usize, open: i64) {
    let to = |x| Go::To(x);
    p.keys(vec![
        ("Code".into(), to(Place::Repo(r.into())), now == 0),
        (if open > 0 { format!("Issues {}", count(open)) } else { "Issues".into() }, to(Place::Issues(r.into(), false, false)), now == 1),
        ("Pulls".into(), to(Place::Issues(r.into(), true, false)), now == 2),
        ("Commits".into(), to(Place::Commits(r.into(), String::new())), now == 3),
        ("Branches".into(), to(Place::Branches(r.into())), now == 4),
        ("Runs".into(), to(Place::Runs(r.into())), now == 5),
        ("Releases".into(), to(Place::Releases(r.into())), now == 6),
    ]);
}
fn repo_row(p: &mut Pen1, v: &Value, short: bool) {
    // both ways of asking name things differently
    let full = s(v, "/nameWithOwner") + &s(v, "/full_name");
    let stars = n(v, "/stargazerCount") + n(v, "/stargazers_count");
    let when = s(v, "/pushedAt") + &s(v, "/pushed_at");
    let hidden = yes(v, "/isPrivate") || yes(v, "/private");
    let about = s(v, "/description");
    let lang = s(v, "/primaryLanguage/name") + &s(v, "/language");
    let name = if short { full.split('/').nth(1).unwrap_or(&full).to_string() } else { full.clone() };
    let line = if about.is_empty() { "-".into() } else { one_line(&about) };
    let right = join(&[if hidden { "private".into() } else { String::new() }, lang, if stars > 0 { format!("{} *", count(stars)) } else { String::new() }, ago(&when)]);
    p.row(if hidden { "disk" } else { "repo" }, String::new(), name, line, right, Go::To(Place::Repo(full)));
}
fn person(p: &mut Pen1, w: &Value, me: bool) {
    let login = s(w, "/login");
    let (name, bio) = (s(w, "/name"), s(w, "/bio") + &s(w, "/description"));
    let mut lines = vec![];
    if !bio.is_empty() {
        lines.push(one_line(&bio));
    }
    let f = n(w, "/followers/totalCount");
    lines.push(join(&[format!("@{login}"), s(w, "/company"), s(w, "/location"), if w["followers"].is_object() { format!("{} follower{}, {} followed", count(f), if f == 1 { "" } else { "s" }, count(n(w, "/following/totalCount"))) } else { String::new() }]));
    p.web = s(w, "/url");
    p.v.push(Block::Head { pic: face(&s(w, "/avatarUrl")), name: if name.is_empty() { login.clone() } else { name }, lines });
    let all = n(w, "/repositories/totalCount");
    let mut k = vec![(format!("All {all} repositories"), Go::To(Place::Repos(if me { String::new() } else { login.clone() })), false)];
    if me {
        k.push(("My stars".into(), Go::To(Place::Stars), false));
        k.push(("New repository".into(), Go::Do(Deed::NewRepo), false));
    } else if w["viewerIsFollowing"].is_boolean() && !yes(w, "/isViewer") {
        let on = yes(w, "/viewerIsFollowing");
        k.push((if on { "Following" } else { "Follow" }.into(), Go::Do(Deed::Follow(login, !on)), on));
    }
    p.keys(k);
    if let Some((d, c)) = days(w) {
        p.v.push(Block::Garden(d, format!("{c} contributions in a year")));
    }
}
fn note_row(p: &mut Pen1, v: &Value) {
    let (kind, repo) = (s(v, "/subject/type"), s(v, "/repository/full_name"));
    let num = s(v, "/subject/url").rsplit('/').next().and_then(|n| n.parse().ok());
    let (sign, go) = match (kind.as_str(), num) {
        ("PullRequest", Some(n)) => ("pull", Go::To(Place::Issue(repo.clone(), n))),
        ("Issue", Some(n)) => ("issue", Go::To(Place::Issue(repo.clone(), n))),
        ("Release", _) => ("tag", Go::To(Place::Releases(repo.clone()))),
        ("CheckSuite", _) => ("runs", Go::To(Place::Runs(repo.clone()))),
        ("Commit", _) => ("commit", Go::To(Place::Commits(repo.clone(), String::new()))),
        _ => ("bell", Go::To(Place::Repo(repo.clone()))),
    };
    let why = s(v, "/reason").replace('_', " ");
    p.row(sign, String::new(), format!("{}{}", if yes(v, "/unread") { "* " } else { "" }, s(v, "/subject/title")), format!("{repo}, {why}"), ago(&s(v, "/updated_at")), go);
}
fn files(p: &mut Pen1, v: &[Value], r: &str, b: &str, most: usize) {
    let mut v: Vec<&Value> = v.iter().collect();
    v.sort_by_key(|f| (f["type"] != "dir", s(f, "/name").to_lowercase()));
    for f in v.iter().take(most) {
        let (name, at, dir) = (s(f, "/name"), s(f, "/path"), f["type"] == "dir");
        let size = n(f, "/size");
        let right = if dir { String::new() } else if size < 1024 { format!("{size} B") } else { format!("{} KB", size / 1024) };
        let go = if dir { Place::Files(r.into(), b.into(), at) } else { Place::File(r.into(), b.into(), at) };
        p.row(if dir { "files" } else if is_picture(&name) { "picture" } else { "file" }, String::new(), name, String::new(), right, Go::To(go));
    }
}
fn run_sign(v: &Value) -> &'static str {
    match (v["status"].as_str(), v["conclusion"].as_str()) {
        (_, Some("success")) => "done",
        (_, Some("failure" | "timed_out" | "startup_failure")) => "bad",
        (_, Some(_)) => "less",
        _ => "runs",
    }
}
fn diff(p: &mut Pen1, v: &[Value]) {
    for f in v {
        p.v.push(Block::Gap(4));
        p.v.push(Block::Text(vec![span(s(f, "/filename"), 1), span(format!("  +{} -{}", n(f, "/additions"), n(f, "/deletions")), 4)], 0));
        p.v.push(Block::Gap(3));
        let t = s(f, "/patch");
        let (mut at, mut c) = (0, vec![]);
        for l in t.lines().take(1200) {
            let k = l.chars().next().unwrap_or(' ');
            if k == '@' {
                at = l.split('+').nth(1).and_then(|t| t.split([',', ' ']).next()?.parse().ok()).unwrap_or(0);
                c.push(('@', 0, l.to_string()));
                continue;
            }
            c.push((if k == '+' || k == '-' { k } else { ' ' }, 0, l.get(1..).unwrap_or("").to_string()));
            at += (k != '-') as usize;
        }
        let _ = at;
        if c.is_empty() {
            c.push(('#', 0, "Nothing to show as text".into()));
        }
        p.v.push(Block::Code(c));
    }
}
/// What is a remark in a program, as far as one sees at the first letters.
fn code(t: &str, name: &str) -> Vec<(char, usize, String)> {
    let end = name.rsplit('.').next().unwrap_or("");
    let marks: &[&str] = match end {
        "py" | "sh" | "fish" | "nix" | "toml" | "yml" | "yaml" | "rb" | "conf" | "Makefile" => &["#"],
        "lua" | "sql" | "hs" => &["--"],
        "html" | "xml" | "svg" => &["<!--"],
        _ => &["//", "/*", "* ", "*/"],
    };
    t.lines().take(4000).enumerate().map(|(i, l)| (if marks.iter().any(|m| l.trim_start().starts_with(m)) { '#' } else { ' ' }, i + 1, l.trim_end().to_string())).collect()
}

/// A page out of what came.
fn write(at: &Place, v: &Value) -> Pen1 {
    let mut p = Pen1::default();
    let base = "https://github.com/";
    match at {
        Place::Home => {
            person(&mut p, &v["who"], true);
            let notes = list(v, "/notes");
            p.v.push(Block::Title(if notes.is_empty() { "Nothing new".into() } else { format!("New for you: {}", notes.len()) }));
            for v in notes.iter().take(5) {
                note_row(&mut p, v);
            }
            p.keys(vec![("All notes".into(), Go::To(Place::Notes), false)]);
            p.v.push(Block::Title("Lately".into()));
            for r in list(v, "/who/repositories/nodes") {
                repo_row(&mut p, r, true);
            }
            p.web = base.into();
        }
        Place::Person(w) => {
            if v["who"].is_null() {
                p.none("Nobody is called so");
            } else {
                person(&mut p, &v["who"], false);
                p.v.push(Block::Title("Repositories".into()));
                for r in list(v, "/who/repositories/nodes") {
                    repo_row(&mut p, r, true);
                }
            }
            p.web = format!("{base}{w}");
        }
        Place::Notes => {
            p.v.push(Block::Title("Notes".into()));
            p.keys(vec![("All read".into(), Go::Do(Deed::Read(String::new())), false)]);
            for v in list(v, "/all") {
                note_row(&mut p, v);
            }
            p.web = format!("{base}notifications");
        }
        Place::Stars | Place::Repos(_) => {
            let n = list(v, "/all").len();
            p.v.push(Block::Title(if *at == Place::Stars { "My stars".into() } else { format!("{n} repositories") }));
            for r in list(v, "/all") {
                repo_row(&mut p, r, false);
            }
            p.web = format!("{base}stars");
        }
        Place::Repo(r) => {
            let v1 = &v["repo"];
            let b = s(v1, "/default_branch");
            let mut lines = vec![];
            let about = s(v1, "/description");
            if !about.is_empty() {
                lines.extend(wrap(&[span(about, 0)], 62).into_iter().take(2).map(|l| l.into_iter().map(|s| s.t).collect::<String>()));
            }
            lines.push(join(&[if yes(v1, "/private") { "private".into() } else { String::new() }, s(v1, "/language"), format!("{} stars", count(n(v1, "/stargazers_count"))), format!("{} forks", count(n(v1, "/forks_count"))), s(v1, "/license/spdx_id").replace("NOASSERTION", "")]));
            p.v.push(Block::Head { pic: face(&s(v1, "/owner/avatar_url")), name: r.clone(), lines });
            sides(&mut p, r, 0, n(v1, "/open_issues_count"));
            let star = yes(v, "/star");
            let owner = r.split('/').next().unwrap_or("").to_string();
            let mut k = vec![
                (if star { "Starred" } else { "Star" }.into(), Go::Do(Deed::Star(r.clone(), !star)), star),
                ("Fork".into(), Go::Do(Deed::Fork(r.clone())), false),
                ("Clone".into(), Go::Do(Deed::Clone(r.clone())), false),
                ("Copy address".into(), Go::Do(Deed::Copy(format!("{base}{r}"))), false),
                (format!("@{owner}"), Go::To(Place::Person(owner)), false),
            ];
            let from = s(v1, "/parent/full_name");
            if !from.is_empty() {
                k.push((format!("From {from}"), Go::To(Place::Repo(from)), false));
            }
            let site = s(v1, "/homepage");
            if !site.is_empty() {
                k.push(("Website".into(), Go::Web(site), false));
            }
            p.keys(k);
            p.v.push(Block::Title(format!("Files on {b}")));
            let f = list(v, "/files");
            files(&mut p, f, r, &b, if f.len() > 14 { 12 } else { 14 });
            if f.len() > 14 {
                p.keys(vec![(format!("All {} files", f.len()), Go::To(Place::Files(r.clone(), b.clone(), String::new())), false)]);
            }
            if let Some(t) = v["readme"].as_str().filter(|t| !t.is_empty()) {
                p.v.push(Block::Gap(6));
                p.v.push(Block::Rule);
                p.words(t, r, &b, "");
            }
            p.web = format!("{base}{r}");
        }
        Place::Files(r, b, d) => {
            p.v.push(Block::Title(if d.is_empty() { r.clone() } else { d.clone() }));
            if let Some((up, _)) = d.rsplit_once('/').or((!d.is_empty()).then_some(("", ""))) {
                p.row("back", String::new(), "..".into(), String::new(), String::new(), Go::To(Place::Files(r.clone(), b.clone(), up.into())));
            }
            files(&mut p, list(v, "/all"), r, b, 1000);
            p.web = format!("{base}{r}/tree/{b}/{d}");
        }
        Place::File(r, b, f) if v["all"].is_array() => return write(&Place::Files(r.clone(), b.clone(), f.clone()), v),
        Place::File(r, b, f) => {
            p.v.push(Block::Title(f.clone()));
            p.keys(vec![("Open in nvim".into(), Go::Do(Deed::Edit(r.clone(), b.clone(), f.clone())), false), ("Its folder".into(), Go::To(Place::Files(r.clone(), b.clone(), f.rsplit_once('/').map_or("", |f| f.0).into())), false)]);
            p.v.push(Block::Gap(5));
            if yes(v, "/picture") {
                p.v.push(Block::Pic { at: picture(f, r, b, ""), alt: f.clone(), go: None });
            } else {
                let t = s(v, "/text");
                let low = f.to_lowercase();
                if low.ends_with(".md") || low.ends_with(".markdown") {
                    p.words(&t, r, b, f.rsplit_once('/').map_or("", |f| f.0));
                } else if t.contains('\0') {
                    p.none("This is not text");
                } else {
                    p.v.push(Block::Code(code(&t, f)));
                }
            }
            p.web = format!("{base}{r}/blob/{b}/{f}");
        }
        Place::Issues(r, pulls, closed) => {
            p.v.push(Block::Title(r.clone()));
            sides(&mut p, r, 1 + *pulls as usize, 0);
            let mut k = vec![("Open".into(), Go::To(Place::Issues(r.clone(), *pulls, false)), !closed), ("Closed".into(), Go::To(Place::Issues(r.clone(), *pulls, true)), *closed)];
            k.push(if *pulls { ("New, from a branch".into(), Go::To(Place::Branches(r.clone())), false) } else { ("New issue".into(), Go::Do(Deed::NewIssue(r.clone())), false) });
            p.keys(k);
            let mut any = false;
            for i in list(v, "/all").iter().filter(|i| *pulls || i["pull_request"].is_null()) {
                issue_row(&mut p, i, r, *pulls);
                any = true;
            }
            if !any {
                p.none(if *closed { "None was ever closed" } else { "None is open" });
            }
            p.web = format!("{base}{r}/{}", if *pulls { "pulls" } else { "issues" });
        }
        Place::Issue(r, k) => issue(&mut p, v, r, *k),
        Place::Diff(r, k) => {
            p.v.push(Block::Title(format!("What #{k} changes")));
            diff(&mut p, list(v, "/all"));
            p.web = format!("{base}{r}/pull/{k}/files");
        }
        Place::Commits(r, b) => {
            p.v.push(Block::Title(if b.is_empty() { r.clone() } else { format!("{r}, {b}") }));
            sides(&mut p, r, 3, 0);
            for c in list(v, "/all") {
                let sha = s(c, "/sha");
                p.row("commit", face(&s(c, "/author/avatar_url")), one_line(&s(c, "/commit/message")), join(&[s(c, "/commit/author/name"), sha.chars().take(7).collect()]), ago(&s(c, "/commit/author/date")), Go::To(Place::Commit(r.clone(), sha)));
            }
            p.web = format!("{base}{r}/commits");
        }
        Place::Commit(r, k) => {
            let m = s(v, "/commit/message");
            p.v.push(Block::Head { pic: face(&s(v, "/author/avatar_url")), name: one_line(&m), lines: vec![join(&[s(v, "/commit/author/name"), ago(&s(v, "/commit/author/date")), k.chars().take(7).collect()]), format!("+{} -{}", n(v, "/stats/additions"), n(v, "/stats/deletions"))] });
            let rest = m.lines().skip(1).collect::<Vec<_>>().join("\n");
            p.words(rest.trim(), r, "", "");
            diff(&mut p, list(v, "/files"));
            p.web = format!("{base}{r}/commit/{k}");
        }
        Place::Branches(r) => {
            p.v.push(Block::Title(r.clone()));
            sides(&mut p, r, 4, 0);
            let main = s(v, "/main");
            for b in list(v, "/all") {
                let name = s(b, "/name");
                p.row("pull", String::new(), name.clone(), String::new(), if name == main { "the main one".into() } else if yes(b, "/protected") { "protected".into() } else { String::new() }, Go::To(Place::Files(r.clone(), name.clone(), String::new())));
                if name != main {
                    p.keys(vec![("Its commits".into(), Go::To(Place::Commits(r.clone(), name.clone())), false), ("New pull request".into(), Go::Do(Deed::NewPull(r.clone(), name, main.clone())), false)]);
                }
            }
            p.web = format!("{base}{r}/branches");
        }
        Place::Releases(r) => {
            p.v.push(Block::Title(r.clone()));
            sides(&mut p, r, 6, 0);
            for v in list(v, "/all") {
                let name = s(v, "/name");
                p.v.push(Block::Title(if name.is_empty() { s(v, "/tag_name") } else { name }));
                p.v.push(Block::Text(vec![span(join(&[s(v, "/tag_name"), ago(&s(v, "/published_at")), if yes(v, "/prerelease") { "a first try".into() } else { String::new() }]), 4)], 0));
                p.v.push(Block::Gap(4));
                p.words(&s(v, "/body"), r, "", "");
                for a in list(v, "/assets") {
                    p.row("down", String::new(), s(a, "/name"), String::new(), format!("{} KB  {} times", n(a, "/size") / 1024, count(n(a, "/download_count"))), Go::Web(s(a, "/browser_download_url")));
                }
            }
            if list(v, "/all").is_empty() {
                p.none("Nothing was released yet");
            }
            p.web = format!("{base}{r}/releases");
        }
        Place::Runs(r) => {
            p.v.push(Block::Title(r.clone()));
            sides(&mut p, r, 5, 0);
            for v in list(v, "/all/workflow_runs") {
                p.row(run_sign(v), String::new(), s(v, "/display_title"), join(&[s(v, "/name"), s(v, "/head_branch"), s(v, "/conclusion").replace('_', " ")]), ago(&s(v, "/created_at")), Go::To(Place::Run(r.clone(), n(v, "/id"))));
            }
            if list(v, "/all/workflow_runs").is_empty() {
                p.none("Nothing runs here");
            }
            p.web = format!("{base}{r}/actions");
        }
        Place::Run(r, k) => {
            let u = &v["run"];
            let state = if u["conclusion"].is_string() { s(u, "/conclusion") } else { s(u, "/status") }.replace('_', " ");
            p.v.push(Block::Head { pic: face(&s(u, "/actor/avatar_url")), name: s(u, "/display_title"), lines: vec![join(&[s(u, "/name"), s(u, "/head_branch")]), join(&[state, ago(&s(u, "/created_at"))])] });
            p.keys(vec![if u["conclusion"].is_string() { ("Run again".into(), Go::Do(Deed::Again(r.clone(), *k)), false) } else { ("Stop it".into(), Go::Do(Deed::Stop(r.clone(), *k)), false) }]);
            for j in list(v, "/jobs") {
                p.row(run_sign(j), String::new(), s(j, "/name"), String::new(), s(j, "/conclusion").replace('_', " "), Go::Web(s(j, "/html_url")));
                for t in list(j, "/steps") {
                    p.v.push(Block::Text(vec![span(format!("{} ", match run_sign(t) { "done" => "+", "bad" => "x", "runs" => "~", _ => "-" }), 1), span(s(t, "/name"), 4)], 18));
                }
                p.v.push(Block::Gap(5));
            }
            p.web = s(u, "/html_url");
        }
        Place::Search(t, k) => {
            let to = |k: u8| Go::To(Place::Search(t.clone(), k));
            p.keys(["Repositories", "People", "Issues", "Code"].iter().enumerate().map(|(i, n)| (n.to_string(), to(i as u8), *k == i as u8)).collect());
            p.v.push(Block::Text(vec![span(format!("{} found", count(n(v, "/total_count"))), 4)], 0));
            p.v.push(Block::Gap(4));
            for v in list(v, "/items") {
                match k {
                    0 => repo_row(&mut p, v, false),
                    1 => p.row("user", face(&s(v, "/avatar_url")), s(v, "/login"), s(v, "/type"), String::new(), Go::To(Place::Person(s(v, "/login")))),
                    2 => {
                        let r = s(v, "/repository_url").trim_start_matches("https://api.github.com/repos/").to_string();
                        issue_row(&mut p, v, &r, !v["pull_request"].is_null());
                    }
                    _ => {
                        let r = s(v, "/repository/full_name");
                        p.row("file", String::new(), s(v, "/path"), r.clone(), String::new(), Go::To(Place::File(r, "HEAD".into(), s(v, "/path"))));
                    }
                }
            }
            p.web = format!("{base}search?q={}", part(t));
        }
    }
    p
}
fn issue_row(p: &mut Pen1, i: &Value, r: &str, pull: bool) {
    let k = n(i, "/number");
    let labels: Vec<String> = list(i, "/labels").iter().take(3).map(|l| format!("[{}]", s(l, "/name"))).collect();
    let sign = match (pull, i["state"].as_str() == Some("closed")) {
        (true, _) => "pull",
        (_, true) => "done",
        _ => "issue",
    };
    let said = n(i, "/comments");
    p.row(sign, String::new(), s(i, "/title"), join(&[format!("#{k} by {}", s(i, "/user/login")), if yes(i, "/draft") { "draft".into() } else { String::new() }, labels.join(" ")]), join(&[if said > 0 { format!("{said} said") } else { String::new() }, ago(&s(i, "/created_at"))]), Go::To(Place::Issue(r.into(), k)));
}
fn issue(p: &mut Pen1, v: &Value, r: &str, k: i64) {
    let (o, pull) = (&v["one"], &v["pull"]);
    let is_pull = pull.is_object() && !pull["number"].is_null();
    let open = o["state"] == "open";
    let state = if yes(pull, "/merged") { "merged" } else if !open { "closed" } else if yes(pull, "/draft") { "draft" } else { "open" };
    let mut lines = vec![format!("{r} #{k}, {state}")];
    if is_pull {
        lines.push(format!("{} into {}   +{} -{} in {} files", s(pull, "/head/ref"), s(pull, "/base/ref"), n(pull, "/additions"), n(pull, "/deletions"), n(pull, "/changed_files")));
    }
    let labels: Vec<String> = list(o, "/labels").iter().map(|l| format!("[{}]", s(l, "/name"))).collect();
    if !labels.is_empty() {
        lines.push(labels.join(" "));
    }
    p.v.push(Block::Head { pic: face(&s(o, "/user/avatar_url")), name: s(o, "/title"), lines });
    let me = r.to_string();
    let mut b: Vec<(String, Go, bool)> = vec![("Write".into(), Go::Do(Deed::Comment(me.clone(), k)), false), ("Like".into(), Go::Do(Deed::Like(me.clone(), k)), false)];
    if is_pull {
        b.push(("What changes".into(), Go::To(Place::Diff(me.clone(), k)), false));
        b.push(("Commits".into(), Go::To(Place::Commits(me.clone(), s(pull, "/head/ref"))), false));
        if open {
            b.push(("Approve".into(), Go::Do(Deed::Review(me.clone(), k, "APPROVE")), false));
            b.push(("Ask for changes".into(), Go::Do(Deed::Review(me.clone(), k, "REQUEST_CHANGES")), false));
            b.push(("Merge".into(), Go::Do(Deed::Merge(me.clone(), k, "merge")), false));
            b.push(("Squash".into(), Go::Do(Deed::Merge(me.clone(), k, "squash")), false));
        }
    }
    if !yes(pull, "/merged") {
        b.push((if open { "Close" } else { "Open again" }.into(), Go::Do(Deed::Close(me.clone(), k, open)), false));
    }
    b.push((r.split('/').nth(1).unwrap_or(r).into(), Go::To(Place::Repo(me)), false));
    p.keys(b);
    if is_pull && open && pull["mergeable"] == false {
        p.v.push(Block::Text(vec![span("It does not fit together with the main branch any more", 1)], 0));
    }
    let runs = list(v, "/runs");
    if !runs.is_empty() {
        let bad = runs.iter().filter(|r| run_sign(r) == "bad").count();
        let on = runs.iter().filter(|r| run_sign(r) == "runs").count();
        p.v.push(Block::Title(if bad > 0 { format!("{bad} of {} checks failed", runs.len()) } else if on > 0 { format!("{on} of {} checks still run", runs.len()) } else { format!("All {} checks are fine", runs.len()) }));
        for r in runs.iter().filter(|r| bad + on == 0 || run_sign(r) != "done").take(8) {
            p.row(run_sign(r), String::new(), s(r, "/name"), String::new(), ago(&s(r, "/started_at")), Go::Web(s(r, "/html_url")));
        }
    }
    let mut all: Vec<(&Value, String)> = vec![(o, s(o, "/created_at"))];
    all.extend(list(v, "/said").iter().map(|c| (c, s(c, "/created_at"))));
    all.extend(list(v, "/reviews").iter().filter(|c| !s(c, "/body").is_empty() || c["state"] != "COMMENTED").map(|c| (c, s(c, "/submitted_at"))));
    all[1..].sort_by(|a, b| a.1.cmp(&b.1));
    for (c, when) in all {
        let who = s(c, "/user/login");
        let how = match c["state"].as_str() {
            Some("APPROVED") => "approved, ",
            Some("CHANGES_REQUESTED") => "asks for changes, ",
            _ => "",
        };
        let likes = n(c, "/reactions/total_count");
        p.v.push(Block::Gap(5));
        let go = p.to(Go::To(Place::Person(who.clone())));
        p.v.push(Block::Who { pic: face(&s(c, "/user/avatar_url")), name: who, when: format!("{how}{}{}", if likes > 0 { format!("{likes} liked it  ") } else { String::new() }, ago(&when)), go });
        p.words(&s(c, "/body"), r, "HEAD", "");
    }
    p.web = format!("https://github.com/{r}/{}/{k}", if is_pull { "pull" } else { "issues" });
}

// what goes on beside it ----------------------------------------------------------------------------------------------
struct Side {
    garden: Option<(Vec<u8>, i64)>,
    new: bool,
    waiting: Option<usize>,
}
static SIDE: Mutex<Side> = Mutex::new(Side { garden: None, new: false, waiting: None });
fn kept(p: &str) -> PathBuf {
    cache().join("github").join(name_of(p))
}
pub fn garden() -> Option<(Vec<u8>, i64)> {
    serde_json::from_slice(&std::fs::read(kept("garden")).ok()?).ok()
}
/// Looks now and then, as long as somebody is signed in, at the days and at what is new.
pub fn grown() -> Option<(Vec<u8>, i64)> {
    static ON: OnceLock<()> = OnceLock::new();
    ON.get_or_init(|| {
        let at = std::env::var_os("XDG_CONFIG_HOME").map_or(crate::files::home().join(".config"), PathBuf::from);
        let at = std::env::var_os("GH_CONFIG_DIR").map_or(at.join("gh"), PathBuf::from).join("hosts.yml");
        std::thread::spawn(move || loop {
            if at.is_file() && on_path("gh").is_some() {
                let g = graph("query{viewer{contributionsCollection{contributionCalendar{totalContributions weeks{contributionDays{contributionLevel}}}}}}", "").ok().and_then(|v| days(&v["viewer"]));
                let n = api("notifications?per_page=50").ok().and_then(|v| Some(v.as_array()?.len()));
                if let Ok(mut s) = SIDE.lock() {
                    if let Some(g) = g {
                        keep(&kept("garden"), json!(g).to_string().as_bytes());
                        (s.garden, s.new) = (Some(g), true);
                    }
                    s.new |= n != s.waiting;
                    s.waiting = n;
                }
            }
            std::thread::sleep(Duration::from_secs(if at.is_file() { 900 } else { 60 }));
        });
    });
    let mut s = SIDE.try_lock().ok()?;
    std::mem::take(&mut s.new).then(|| s.garden.clone()).flatten()
}
pub fn waiting() -> Option<usize> {
    SIDE.try_lock().ok()?.waiting
}

// the program ---------------------------------------------------------------------------------------------------------
struct Sheet {
    at: Place,
    page: Option<Page>,
    go: Vec<Go>,
    web: String,
    trouble: Option<String>,
    /// the newest is there
    fresh: bool,
    when: Instant,
}
/// Something is being written.
struct Draft {
    deed: Deed,
    name: &'static str,
    title: Option<String>,
    body: String,
    /// the keys go to the title
    head: bool,
}
/// Somebody is signing in: gh has a code, which is typed in on GitHub's own page, and waits for that.
struct Door {
    pid: u32,
    heard: std::sync::Arc<std::sync::Mutex<(Option<String>, Option<Result<(), String>>)>>,
    begun: Instant,
    copied: bool,
}
impl Drop for Door {
    fn drop(&mut self) {
        if self.pid > 0 {
            unsafe { libc::kill(self.pid as i32, libc::SIGTERM) };
        }
    }
}
const DOOR: &str = "https://github.com/login/device";
/// The code in what gh says: four signs, a line, four signs.
fn code_in(t: &str) -> Option<String> {
    t.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').find(|w| w.len() == 9 && w.as_bytes()[4] == b'-' && w.bytes().enumerate().all(|(i, c)| i == 4 || c.is_ascii_uppercase() || c.is_ascii_digit())).map(String::from)
}
impl Door {
    fn open(wake: &Wake) -> Result<Door, String> {
        use std::{io::{BufRead, BufReader}, process::{Command, Stdio}};
        let mut c = Command::new("gh").args(["auth", "login", "--hostname", "github.com", "--git-protocol", "https", "--web", "--skip-ssh-key"])
            .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()
            .map_err(|_| "GitHub's own program gh is not on this machine".to_string())?;
        let heard: std::sync::Arc<std::sync::Mutex<(Option<String>, Option<Result<(), String>>)>> = Default::default();
        let d = Door { pid: c.id(), heard: heard.clone(), begun: Instant::now(), copied: false };
        let wake = wake.clone();
        std::thread::spawn(move || {
            let mut last = String::new();
            for l in BufReader::new(c.stderr.take().unwrap()).split(b'\n').map_while(Result::ok) {
                let l = String::from_utf8_lossy(&l).to_string();
                if let (Some(k), Ok(mut h)) = (code_in(&l), heard.lock()) {
                    h.0 = Some(k);
                    wake();
                }
                if !l.trim().is_empty() {
                    last = l.trim().into();
                }
            }
            let ok = c.wait().is_ok_and(|s| s.success());
            if let Ok(mut h) = heard.lock() {
                h.1 = Some(if ok { Ok(()) } else { Err(last) });
            }
            wake();
        });
        Ok(d)
    }
    fn code(&self) -> Option<String> {
        self.heard.lock().ok()?.0.clone()
    }
}
pub struct GitHub {
    door: Option<Door>,
    wake: Wake,
    way: Vec<Sheet>,
    now: usize,
    text: String,
    pics: Pics,
    tx: mpsc::Sender<Got>,
    rx: mpsc::Receiver<Got>,
    draft: Option<Draft>,
    doing: Option<(Deed, Later<Result<String, String>>)>,
    /// a click that is not to be taken back wants a second one
    sure: Option<(usize, Instant)>,
    cheer: Instant,
    glad: bool,
    tell: Option<Reply>,
    asked: Instant,
    low: Cell<bool>,
}
const SLOW: f32 = 420.;

impl GitHub {
    pub fn new(wake: Wake) -> GitHub {
        let (tx, rx) = mpsc::channel();
        let past = Instant::now() - Duration::from_secs(5);
        let mut g = GitHub { door: None, wake, way: vec![], now: 0, text: String::new(), pics: Pics::new(std::sync::Arc::new(|| {})), tx, rx, draft: None, doing: None, sure: None, cheer: past, glad: false, tell: None, asked: past, low: Cell::new(false) };
        g.pics = Pics::new(g.wake.clone());
        g.go(Place::Home);
        g
    }
    fn go(&mut self, at: Place) {
        self.way.truncate(self.now + 1);
        // far back enough
        if self.way.len() > 40 {
            self.way.remove(0);
        }
        self.way.push(Sheet { at: at.clone(), page: None, go: vec![], web: "https://github.com".into(), trouble: None, fresh: false, when: Instant::now() });
        self.now = self.way.len() - 1;
        self.ask(at, true);
    }
    /// First what was there the last time, then what is there now.
    fn ask(&mut self, at: Place, old: bool) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        self.asked = Instant::now();
        std::thread::spawn(move || {
            let file = kept(&format!("{at:?}"));
            let was = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok());
            let page = |v: &Value| {
                let p = write(&at, v);
                (p.v, p.go, p.web)
            };
            if let Some(v) = was.as_ref().filter(|_| old) {
                let _ = tx.send((at.clone(), Ok(page(v)), false));
                wake();
            }
            let r = ask(&at);
            if let Ok(v) = &r {
                keep(&file, v.to_string().as_bytes());
            }
            let _ = tx.send((at.clone(), r.map(|v| page(&v)), true));
            wake();
            tidy();
        });
    }
    fn back(&mut self, by: i32) {
        let to = (self.now as i32 + by).clamp(0, self.way.len() as i32 - 1) as usize;
        if to != self.now {
            self.now = to;
            if let Some(p) = &mut self.way[to].page {
                p.born = Instant::now();
            }
            if self.way[to].when.elapsed().as_secs() > 120 {
                self.way[to].fresh = false;
                let at = self.way[to].at.clone();
                self.ask(at, false);
            }
        }
    }
    fn find(&mut self) {
        let t = std::mem::take(&mut self.text).trim().to_string();
        let t1 = t.trim_start_matches("https://github.com/").trim_matches('/').to_string();
        if t.is_empty() {
        } else if t.starts_with("https://github.com/") {
            if let Go::To(p) = lead(&t, "", "", "") {
                self.go(p);
            }
        } else if let Some(w) = t.strip_prefix('@') {
            self.go(Place::Person(w.into()));
        } else if t1.split('/').count() == 2 && !t1.contains(' ') {
            self.go(Place::Repo(t1));
        } else {
            self.go(Place::Search(t, 0));
        }
    }
    fn follow(&mut self, k: usize) -> Reply {
        let g = self.way[self.now].go.get(k)?.clone();
        let sure = self.sure.take().is_some_and(|s| s.0 == k && s.1.elapsed().as_secs() < 4);
        match g {
            Go::To(p) => self.go(p),
            Go::Web(u) => return Some(Say::Web(u)),
            Go::SignIn => match Door::open(&self.wake) {
                Ok(d) => self.door = Some(d),
                Err(e) => return Some(Say::Tell(e)),
            },
            Go::Do(d) => {
                let hard = matches!(d, Deed::Close(..) | Deed::Merge(..) | Deed::Fork(..) | Deed::Stop(..) | Deed::Review(_, _, "APPROVE"));
                if hard && !sure {
                    self.sure = Some((k, Instant::now()));
                    return None;
                }
                return self.start(d);
            }
            Go::None => {}
        }
        None
    }
    fn start(&mut self, d: Deed) -> Reply {
        let draft = |name, title: bool| Some(Draft { deed: d.clone(), name, title: title.then(String::new), body: String::new(), head: title });
        match &d {
            Deed::Comment(..) => self.draft = draft("What do you want to say?", false),
            Deed::Review(_, _, "REQUEST_CHANGES") => self.draft = draft("What should be changed?", false),
            Deed::NewIssue(_) => self.draft = draft("A new issue", true),
            Deed::NewPull(..) => self.draft = draft("A new pull request", true),
            Deed::NewRepo => self.draft = draft("A new repository, private", true),
            Deed::Copy(t) => return Some(Say::Copy(t.clone())),
            Deed::Clone(r) => {
                return Some(Say::Shell(format!("Clone {r}"), format!("cd ~ && gh repo clone '{}' && cd '{}' && exec ${{SHELL:-sh}}", r.replace('\'', ""), r.split('/').nth(1).unwrap_or(".").replace('\'', ""))));
            }
            _ => self.perform(d, String::new(), String::new()),
        }
        None
    }
    fn perform(&mut self, d: Deed, title: String, body: String) {
        if self.doing.is_some() {
            return;
        }
        let e = d.clone();
        self.doing = Some((d, Later::start(&self.wake, move || perform(&e, &title, &body))));
        self.asked = Instant::now();
    }
    fn hand_in(&mut self) {
        if let Some(d) = self.draft.take() {
            let title = d.title.clone().unwrap_or_default().trim().to_string();
            if d.title.is_some() && title.is_empty() || d.title.is_none() && d.body.trim().is_empty() {
                self.draft = Some(d);
                return;
            }
            self.perform(d.deed, title, d.body);
        }
    }
    fn busy(&self) -> bool {
        self.doing.is_some() || !self.way[self.now].fresh && self.way[self.now].trouble.is_none()
    }
}
/// The code, large, one sign after the other; and what to do with it.
fn door(p: &mut Pen, id: u64, (x, y, w, h): R, d: &Door) {
    let (plain, quiet, line, ground) = (p.c.plain(), p.quiet(), p.line(), p.ground());
    let my = y + h / 2 - 50;
    if plain {
        let t = d.code().unwrap_or("One moment".into());
        p.c.middle(x, my + 40, w, &t, TOP);
    } else if let Some(c) = d.code() {
        p.c.middle(x, my, w, "Type this on GitHub's page", quiet);
        let step = 20;
        let left = x + (w - 9 * step) / 2;
        for (i, l) in c.chars().enumerate() {
            let t = crate::motion::over(p.part(d.begun, 320., 300. + i as f32 * 60.));
            let (lx, ly) = (left + i as i32 * step, my + 16 + ((1. - t) * 18.) as i32);
            if l == '-' {
                p.c.rect(lx + 6, ly + 13, 7, 2, quiet);
            } else if t > 0. {
                p.c.field(lx, ly, 18, 28, ground, line, p.round);
                p.c.text_k(lx + 4, ly + 7, &l.to_string(), TOP, 2);
            }
        }
    } else {
        p.c.middle(x, my + 24, w, "GitHub makes a code", quiet);
    }
    let keys = [(30, if d.copied { "Copied" } else { "Copy the code" }), (31, "Open the page here"), (32, "Copy its address"), (33, "Not now")];
    let all: i32 = keys.iter().map(|k| p.c.wide(k.1) + 14).sum::<i32>() - 5;
    let (mut tx, ty) = (x + ((w - all) / 2).max(4), my + 54);
    for (n, t) in keys {
        tool(p, id, n, tx, ty, t, n == if d.copied { 31 } else { 30 });
        tx += p.c.wide(t) + 14;
    }
    p.c.middle(x, my + 80, w, "github.com/login/device works on any phone or tablet too", quiet);
    // three dots that wait
    let on = (p.d.begun.elapsed().as_millis() / 260 % 4) as i32;
    for i in 0..3 {
        p.c.rect(x + w / 2 - 9 + i * 8, my + 97 - (i == on && p.d.lively()) as i32 * 2, 3, 3, if i == on { TOP } else { line });
    }
}
/// Old pages are thrown away, now and then.
fn tidy() {
    static LAST: OnceLock<()> = OnceLock::new();
    if LAST.set(()).is_err() {
        return;
    }
    for d in ["github", "pictures"] {
        let Ok(all) = std::fs::read_dir(cache().join(d)) else { continue };
        for f in all.flatten() {
            if f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 30 * 86400)) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}
fn perform(d: &Deed, title: &str, body: &str) -> Result<String, String> {
    let none = json!({});
    match d {
        Deed::Star(r, on) => send(if *on { "PUT" } else { "DELETE" }, &format!("user/starred/{r}"), none).map(|_| if *on { "It has your star" } else { "The star is taken back" }.into()),
        Deed::Follow(w, on) => send(if *on { "PUT" } else { "DELETE" }, &format!("user/following/{w}"), none).map(|_| if *on { format!("You follow {w}") } else { format!("You follow {w} no more") }),
        Deed::Fork(r) => send("POST", &format!("repos/{r}/forks"), none).map(|_| "Your own copy is on its way".into()),
        Deed::Read(_) => send("PUT", "notifications", json!({ "read": true })).map(|_| "All read".into()),
        Deed::Comment(r, k) => send("POST", &format!("repos/{r}/issues/{k}/comments"), json!({ "body": body })).map(|_| "It is said".into()),
        Deed::Close(r, k, on) => send("PATCH", &format!("repos/{r}/issues/{k}"), json!({ "state": if *on { "closed" } else { "open" } })).map(|_| if *on { "Closed" } else { "Open again" }.into()),
        Deed::Merge(r, k, how) => send("PUT", &format!("repos/{r}/pulls/{k}/merge"), json!({ "merge_method": how })).map(|_| "Merged".into()),
        Deed::Review(r, k, how) => send("POST", &format!("repos/{r}/pulls/{k}/reviews"), json!({ "event": how, "body": body })).map(|_| "Your word is given".into()),
        Deed::Like(r, k) => send("POST", &format!("repos/{r}/issues/{k}/reactions"), json!({ "content": "+1" })).map(|_| "You like it".into()),
        Deed::NewIssue(r) => send("POST", &format!("repos/{r}/issues"), json!({ "title": title, "body": body })).map(|_| "The issue is open".into()),
        Deed::NewPull(r, from, to) => send("POST", &format!("repos/{r}/pulls"), json!({ "title": title, "body": body, "head": from, "base": to })).map(|_| "The pull request is open".into()),
        Deed::NewRepo => send("POST", "user/repos", json!({ "name": title.replace(' ', "-"), "description": body, "private": true, "auto_init": true })).map(|_| "It is there".into()),
        Deed::Again(r, k) => send("POST", &format!("repos/{r}/actions/runs/{k}/rerun"), none).map(|_| "It runs again".into()),
        Deed::Stop(r, k) => send("POST", &format!("repos/{r}/actions/runs/{k}/cancel"), none).map(|_| "It will stop".into()),
        Deed::Edit(r, b, f) => {
            let t = run("gh", &["api", &format!("repos/{r}/contents/{}?ref={}", part(f), part(b)), "-H", "Accept: application/vnd.github.raw"], None).map_err(plainly)?;
            let to = cache().join("files").join(r).join(f);
            keep(&to, &t);
            Ok(to.to_string_lossy().into())
        }
        Deed::Copy(_) | Deed::Clone(_) => Ok(String::new()),
    }
}

impl App for GitHub {
    fn least(&self) -> (i32, i32) {
        (290, 150)
    }
    fn name(&self) -> Option<String> {
        Some(match &self.way[self.now].at {
            Place::Home => "GitHub".into(),
            Place::Person(w) => w.clone(),
            Place::Repo(r) | Place::Files(r, ..) | Place::Issues(r, ..) | Place::Commits(r, _) | Place::Commit(r, _) | Place::Branches(r) | Place::Releases(r) | Place::Runs(r) | Place::Run(r, _) => r.clone(),
            Place::File(_, _, f) => f.rsplit('/').next().unwrap_or(f).into(),
            Place::Issue(r, k) | Place::Diff(r, k) => format!("{r} #{k}"),
            Place::Search(t, _) => format!("Search: {t}"),
            Place::Notes => "Notes".into(),
            _ => "Repositories".into(),
        })
    }
    fn tick(&mut self) -> bool {
        let mut new = self.pics.news();
        while let Ok((at, r, last)) = self.rx.try_recv() {
            for s in self.way.iter_mut().filter(|s| s.at == at) {
                match &r {
                    Ok((b, g, w)) => {
                        match &mut s.page {
                            Some(p) => p.renew(b.clone()),
                            None => s.page = Some(Page::new(b.clone())),
                        }
                        (s.go, s.web, s.trouble) = (g.clone(), w.clone(), None);
                    }
                    Err(e) => {
                        s.trouble = Some(e.clone());
                        if e == SIGNED_OUT {
                            s.page = None;
                        }
                    }
                }
                (s.fresh, s.when) = (last, Instant::now());
            }
            new = true;
        }
        if let Some(r) = self.door.as_ref().and_then(|d| d.heard.lock().ok()?.1.take()) {
            if let Some(mut d) = self.door.take() {
                d.pid = 0;
            }
            match r {
                Ok(()) => {
                    (self.glad, self.cheer) = (true, Instant::now());
                    self.tell = Some(Some(Say::Tell("You are signed in to GitHub".into())));
                    crate::sound::cue(crate::sound::Cue::Came);
                    self.click(4, (0, 0), false);
                }
                Err(e) => self.tell = Some(Some(Say::Tell(if e.contains("expired") { "The code is too old now, please try again".into() } else if e.is_empty() { "That did not work".into() } else { e }))),
            }
            new = true;
        }
        if let Some(r) = self.doing.as_ref().and_then(|d| d.1.take()) {
            let (d, _) = self.doing.take().unwrap();
            match r {
                Ok(t) if matches!(d, Deed::Edit(..)) => {
                    self.tell = Some(Some(Say::Shell(t.rsplit('/').next().unwrap_or("File").into(), format!("nvim '{}'", t.replace('\'', "'\\''")))));
                }
                Ok(t) => {
                    self.tell = Some(Some(Say::Tell(t)));
                    self.glad = matches!(d, Deed::Star(_, true) | Deed::Merge(..) | Deed::Like(..) | Deed::Follow(_, true) | Deed::Review(_, _, "APPROVE"));
                    self.cheer = Instant::now();
                    let at = self.way[self.now].at.clone();
                    self.way[self.now].fresh = false;
                    self.ask(at, false);
                }
                Err(e) => self.tell = Some(Some(Say::Tell(e))),
            }
            new = true;
        }
        if self.sure.is_some_and(|s| s.1.elapsed().as_secs() >= 4) {
            self.sure = None;
            new = true;
        }
        new
    }
    /// What is to be told, once it is done.
    fn news(&mut self) -> Reply {
        self.tell.take().flatten()
    }
    fn since(&self) -> Option<Instant> {
        let p = self.way[self.now].page.as_ref().map(|p| p.since());
        Some(p.unwrap_or(self.cheer).max(self.cheer).max(self.pics.since().unwrap_or(self.cheer)))
    }
    fn loops(&self) -> bool {
        self.door.is_some() || self.busy()
    }
    fn dances(&self) -> bool {
        self.busy() && self.asked.elapsed().as_secs() < 30
    }
    fn draw(&self, p: &mut Pen, id: u64, r: R, front: bool) {
        let (x, y, w, h) = r;
        let (plain, quiet) = (p.c.plain(), p.quiet());
        let sheet = &self.way[self.now];
        let foot = if plain { 8 } else { 13 };
        let top = if plain { 16 } else { TOOLS };
        let body = (x, y + top, w, h - top - foot);
        p.touch(body, id, 9);
        match &sheet.page {
            Some(page) => page.draw(p, id, body, &self.pics, front && self.draft.is_none()),
            None if sheet.trouble.is_none() => tree(p, body, self.asked),
            None => {}
        }
        if let Some(d) = &self.door {
            door(p, id, body, d);
        } else if let Some(e) = sheet.trouble.as_ref().filter(|_| sheet.page.is_none()) {
            let my = body.1 + body.3 / 2 - 24;
            if !plain {
                p.icon(x + w / 2 - 17, my - 24, "github", p.plays(id), 1);
            }
            let t = crate::draw::short(p, e, w - 20);
            p.c.middle(x, my + 18, w, &t, TOP);
            if e == SIGNED_OUT {
                let tw = p.c.wide("Sign in") + 9;
                tool(p, id, 7, x + (w - tw) / 2, my + 32, "Sign in", true);
            }
        }
        // the click that wants to be sure
        if let (Some((k, _)), Some(a)) = (self.sure, p.place_of(id, GOES + self.sure.map_or(0, |s| s.0))) {
            let t = "Really?";
            let tw = (p.c.wide(t) + 9).max(a.2 - 2);
            tool(p, id, GOES + k, a.0 + 1, a.1, t, true);
            let _ = tw;
        }
        if self.glad {
            let t = p.part(self.cheer, 620., 0.);
            for i in 0..5 {
                p.burst(x + w * (i * 2 + 1) / 10, y + top + 30 + (i % 2) * 22, (t * 1.3 - i as f32 * 0.07).clamp(0., 1.));
            }
        }
        tools(p, (x, y, w));
        tool(p, id, 1, x + 4, y, "back", false);
        tool(p, id, 2, x + 22, y, "next", false);
        tool(p, id, 3, x + 41, y, "Home", sheet.at == Place::Home);
        tool(p, id, 4, x + w - 21, y, "turn", false);
        tool(p, id, 5, x + w - 50, y, "Web", false);
        entry(p, (x + 76, y + 1, (w - 132).max(40)), &self.text, "Look for, or owner/name", front && self.draft.is_none());
        // below: where one is, and a commit that runs along its branch while something comes
        let fy = y + h - foot;
        let (g, line) = (p.ground(), p.line());
        p.c.rect(x, fy, w, foot + 1, g);
        if !plain {
            p.c.rect(x, fy, w, 1, line);
        }
        let ty = fy + if plain { 0 } else { 3 };
        let t = if let Some((d, _)) = &self.doing { format!("{}...", doing(d)) } else if let Some(e) = sheet.trouble.as_ref().filter(|_| sheet.page.is_some()) { format!("As it was: {e}") } else { sheet.web.trim_start_matches("https://").into() };
        let t = crate::draw::short(p, &t, w - 100);
        p.c.text(x + 8, ty, &t, quiet);
        if self.busy() && !plain {
            let n = p.plays(id).unwrap_or(0);
            let (bx, soft) = (x + w - 84, p.soft());
            p.c.rect(bx, fy + 7, 76, 1, soft);
            for k in 0..4 {
                let at = (n * 5 + k * 19) % 76;
                mark_dot(p, bx + at, fy + 7, if k == 0 { TOP } else { quiet });
            }
        } else if !sheet.fresh {
            p.c.right(x + w - 8, ty, "...", quiet);
        }
        if let Some(d) = &self.draft {
            self.write(p, id, d, body, front);
        }
        self.low.set(h < 200);
    }
    fn key(&mut self, c: Code, m: u8) -> Reply {
        if let Some(d) = &mut self.draft {
            let to = match &mut d.title {
                Some(t) if d.head => t,
                _ => &mut d.body,
            };
            match c {
                Code::Esc => self.draft = None,
                Code::Enter if m & (CTRL | ALT) != 0 => self.hand_in(),
                Code::Char('s' | 'd') if m & CTRL != 0 => self.hand_in(),
                Code::Tab => d.head = d.title.is_some() && !d.head,
                Code::Enter if d.head => d.head = false,
                Code::Enter => to.push('\n'),
                Code::Back => _ = to.pop(),
                Code::Char('u') if m & CTRL != 0 => to.clear(),
                Code::Char(l) if m & !SHIFT == 0 => to.push(l),
                _ => {}
            }
            return None;
        }
        let page = self.way[self.now].page.as_ref();
        match c {
            Code::Left if m & ALT != 0 => self.back(-1),
            Code::Right if m & ALT != 0 => self.back(1),
            Code::Enter if !self.text.trim().is_empty() => self.find(),
            Code::Enter => {
                if let Some(k) = page.and_then(|p| p.chosen()) {
                    return self.follow(k);
                }
            }
            Code::Esc if !self.text.is_empty() => self.text.clear(),
            Code::Back if self.text.pop().is_some() => {}
            Code::Back | Code::Left if self.text.is_empty() => self.back(-1),
            Code::Right if self.text.is_empty() => self.back(1),
            Code::Char('r') if m & CTRL != 0 => return self.click(4, (0, 0), false),
            Code::Char('u') if m & CTRL != 0 => self.text.clear(),
            Code::Char(' ') if self.text.is_empty() => _ = page.map(|p| p.leap(1)),
            Code::Char(l) if m & !SHIFT == 0 => self.text.push(l),
            Code::Down => _ = page.map(|p| p.step(1)),
            Code::Up => _ = page.map(|p| p.step(-1)),
            Code::PageDown => _ = page.map(|p| p.leap(1)),
            Code::PageUp => _ = page.map(|p| p.leap(-1)),
            Code::Home => _ = page.map(|p| p.roll.set(0)),
            _ => {}
        }
        None
    }
    fn click(&mut self, k: usize, _: (i32, i32), _: bool) -> Reply {
        match k {
            1 => self.back(-1),
            2 => self.back(1),
            3 => self.go(Place::Home),
            4 => {
                let at = self.way[self.now].at.clone();
                (self.way[self.now].fresh, self.way[self.now].trouble) = (false, None);
                self.ask(at, false);
            }
            5 => return Some(Say::Web(self.way[self.now].web.clone())),
            7 => {
                self.way[self.now].go = vec![Go::SignIn];
                return self.follow(0);
            }
            30 => {
                let c = self.door.as_mut().and_then(|d| {
                    d.copied = true;
                    d.code()
                })?;
                return Some(Say::Copy(c));
            }
            31 => return Some(Say::Web(DOOR.into())),
            32 => return Some(Say::Copy(DOOR.into())),
            33 => self.door = None,
            20 => self.draft = None,
            21 => self.hand_in(),
            22 | 23 => {
                if let Some(d) = &mut self.draft {
                    d.head = k == 22;
                }
            }
            k if k >= GOES && self.draft.is_none() => return self.follow(k - GOES),
            _ => self.sure = None,
        }
        None
    }
    fn other(&mut self, k: usize, _: (i32, i32)) -> Reply {
        // the other button: the same, on the web
        match self.way[self.now].go.get(k.checked_sub(GOES)?)? {
            Go::Web(u) => Some(Say::Copy(u.clone())),
            Go::To(p) => {
                let w = write(p, &Value::Null).web;
                (!w.is_empty()).then(|| Say::Copy(w))
            }
            _ => None,
        }
    }
    fn glides(&self) -> bool {
        true
    }
    fn wheel(&mut self, down: bool) {
        if let Some(p) = &self.way[self.now].page {
            p.roll.by(if down { 48 } else { -48 });
        }
    }
    fn paste(&mut self, t: &str) {
        match &mut self.draft {
            Some(d) => match &mut d.title {
                Some(h) if d.head => h.extend(t.chars().filter(|c| !c.is_control())),
                _ => d.body.push_str(&t.replace('\r', "\n")),
            },
            None => self.text.extend(t.chars().filter(|c| !c.is_control())),
        }
    }
}
fn doing(d: &Deed) -> &'static str {
    match d {
        Deed::Merge(..) => "Merging",
        Deed::Edit(..) => "Fetching it",
        Deed::Comment(..) | Deed::Review(..) => "Sending",
        _ => "On its way",
    }
}
fn mark_dot(p: &mut Pen, x: i32, y: i32, l: u8) {
    p.c.rect(x - 1, y - 1, 3, 3, l);
}
/// While the first page comes: a tree of commits grows.
fn tree(p: &mut Pen, (x, y, w, h): R, since: Instant) {
    let quiet = p.quiet();
    if p.c.plain() {
        return p.c.middle(x, y + h / 2, w, "One moment", quiet);
    }
    let t = since.elapsed().as_secs_f32() * 1000. / SLOW;
    let (n, cx, step) = (7, x + w / 2, 16);
    let low = y + h / 2 + n * step / 2;
    let (ink, soft) = (p.ink(), p.soft());
    for i in 0..n {
        let k = t - i as f32;
        if k <= 0. {
            break;
        }
        let g = out(k);
        let yy = low - i * step;
        if i > 0 {
            p.c.rect(cx, yy, 1, (step as f32 * g) as i32, ink);
        }
        // every second one goes its own way for a while
        let side = match i { 2 | 3 => 1, 4 | 5 => -1, _ => 0 };
        if side != 0 {
            let far = (18. * g) as i32;
            for j in 0..far {
                p.c.rect(cx + side * j, yy - j / 2, 1, 1, ink);
            }
            p.c.rect(cx + side * far - 2, yy - far / 2 - 2, 5, 5, if (t as i32) % n == i { TOP } else { soft });
            p.c.frame(cx + side * far - 2, yy - far / 2 - 2, 5, 5, TOP);
        }
        let s = if (t as i32 - i).rem_euclid(n) == 0 { 4 } else { 3 };
        p.c.rect(cx - s, yy - s, 2 * s + 1, 2 * s + 1, TOP);
        p.c.rect(cx - s + 2, yy - s + 2, 2 * s - 3, 2 * s - 3, soft);
    }
    p.c.middle(x, low + 14, w, "One moment", quiet);
}
impl GitHub {
    fn write(&self, p: &mut Pen, id: u64, d: &Draft, (x, y, w, h): R, front: bool) {
        let plain = p.c.plain();
        let r = (x + 10, y + 6, w - 20, h - 12);
        let r = if plain { (r.0 / 4 * 4, r.1 / 8 * 8, r.2 / 4 * 4, r.3 / 8 * 8) } else { r };
        p.float(r);
        p.touch(r, id, 23);
        let quiet = p.quiet();
        p.c.text(r.0 + 10, r.1 + if plain { 0 } else { 7 }, d.name, TOP);
        let mut ty = r.1 + if plain { 8 } else { 22 };
        if let Some(t) = &d.title {
            entry(p, (r.0 + 8, ty, r.2 - 16), t, "Its name", front && d.head);
            p.touch((r.0 + 8, ty, r.2 - 16, 15), id, 22);
            ty += if plain { 8 } else { 21 };
        }
        let end = r.1 + r.3 - if plain { 8 } else { 22 };
        let line = p.line();
        p.c.field(r.0 + 8, ty, r.2 - 16, end - ty - 2, GROUND, if d.head { line } else { TOP }, p.round);
        let (one, lh) = if plain { (4, 8) } else { (6, 11) };
        let all: Vec<Vec<Span>> = wrap(&[span(format!("{}{}", d.body, if d.head { "" } else { "_" }), 0)], ((r.2 - 30) / one) as usize);
        let fit = ((end - ty - 10) / lh).max(1) as usize;
        for (i, l) in all[all.len().saturating_sub(fit)..].iter().enumerate() {
            let t: String = l.iter().map(|s| s.t.as_str()).collect();
            p.c.text(r.0 + 14, ty + gap(plain) + i as i32 * lh, &t, TOP);
        }
        if d.body.is_empty() && d.head {
            p.c.text(r.0 + 14, ty + gap(plain), "More about it", quiet);
        }
        tool(p, id, 21, r.0 + r.2 - 9 - p.c.wide("Send") - 9, end + 1, "Send", true);
        tool(p, id, 20, r.0 + 8, end + 1, "Leave it", false);
        p.c.middle(r.0, end + if plain { 1 } else { 6 }, r.2, "ctrl+s sends", quiet);
    }
}
fn gap(plain: bool) -> i32 {
    if plain { 0 } else { 5 }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn codes() {
        assert_eq!(code_in("! First copy your one-time code: AB12-9Z3K").as_deref(), Some("AB12-9Z3K"));
        assert_eq!(code_in("! One-time code (AB12-9Z3K) copied to clipboard").as_deref(), Some("AB12-9Z3K"));
        assert_eq!(code_in("Open this URL: https://github.com/login/device one-time"), None);
    }
    #[test]
    fn addresses() {
        assert_eq!(lead("https://github.com/a/b/issues/7#x", "", "", ""), Go::To(Place::Issue("a/b".into(), 7)));
        assert_eq!(lead("https://github.com/a/b/blob/main/src/x.rs", "", "", ""), Go::To(Place::File("a/b".into(), "main".into(), "src/x.rs".into())));
        assert_eq!(lead("../docs/a.md", "a/b", "main", "x/y"), Go::To(Place::File("a/b".into(), "main".into(), "x/docs/a.md".into())));
        assert_eq!(lead("https://e.org", "", "", ""), Go::Web("https://e.org".into()));
        assert_eq!(picture("pictures/a b.png", "a/b", "main", ""), "gh:repos/a/b/contents/pictures/a%20b.png?ref=main");
        for odd in ["https://github.com/", "https://github.com", "https://github.com/a/b/c/d/e", "", "#", "/", "../.."] {
            lead(odd, "a/b", "m", "");
        }
    }
    /// No page breaks over something that is missing.
    #[test]
    fn empty_pages() {
        let r = || "a/b".to_string();
        for p in [Place::Home, Place::Notes, Place::Stars, Place::Person(r()), Place::Repos(r()), Place::Repo(r()), Place::Files(r(), r(), r()), Place::File(r(), r(), r()), Place::Issues(r(), true, false), Place::Issue(r(), 1), Place::Diff(r(), 1), Place::Commits(r(), r()), Place::Commit(r(), r()), Place::Branches(r()), Place::Releases(r()), Place::Runs(r()), Place::Run(r(), 1), Place::Search(r(), 2)] {
            for v in [Value::Null, json!([]), json!({ "all": [{}], "items": [{}], "said": [null], "who": {} })] {
                write(&p, &v);
            }
        }
    }
}
