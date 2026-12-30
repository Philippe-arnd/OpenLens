//! The HTML part of the Monday email (#1447): the same week as the Digest
//! page, in one column. It is no page: a mail program drops style sheets,
//! drawings and scripts, so this file, and it alone, writes inline styles. A
//! test keeps it out of the pages, whose security policy forbids them.
//!
//! It sets no colour of text and no background: the mail program picks both,
//! on a light or a dark screen, and they stay readable together. A change is
//! written, with its sign.
//!
//! What the app or an author wrote is text and never a link ([`plain`]), and
//! every link goes to this server. No text of a user, no address and no
//! author is in it.

use maud::{DOCTYPE, Markup, html};
use openlens_engine::owners::Yours;
use openlens_engine::{Digest, Measure};

use crate::digest_page::{day_words, not_read};

/// A project of the email.
pub struct EmailPart<'a> {
    /// Its id.
    pub id: &'a str,
    /// Its name.
    pub name: &'a str,
    /// Its week; none when it could not be computed.
    pub digest: Option<&'a Digest>,
    /// What the reader owns in it.
    pub yours: Option<&'a Yours>,
}

/// The email of one reader.
pub struct EmailView<'a> {
    /// The public URL of the server, without a slash at its end.
    pub base: &'a str,
    /// Its projects, in the portfolio's order.
    pub parts: &'a [EmailPart<'a>],
    /// Why they get it, the last line.
    pub why: &'a str,
}

const TABLE: &str = "width:100%;max-width:600px;margin:0 auto;border-collapse:collapse";
const CELL: &str = "padding:16px;font-family:-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;font-size:16px;line-height:24px;word-break:break-word";
const H1: &str = "margin:0 0 8px;font-size:24px;line-height:32px";
const H2: &str = "margin:24px 0 8px;padding:24px 0 0;border-top:2px solid #808080;font-size:20px;line-height:28px";
const H3: &str = "margin:24px 0 8px;font-size:16px;line-height:24px";
const P: &str = "margin:0 0 8px";
const STORY: &str = "margin:0 0 8px;font-size:18px;line-height:28px";
/// 44 px high, so that a finger finds it.
const LINK: &str =
    "display:inline-block;padding:10px 0;line-height:24px;color:inherit;text-decoration:underline";

/// `s` as a mail program shows it and nothing more: a program makes a link of
/// what looks like an address, so an invisible break follows each `@`, `/`
/// and `:`, and each dot before a letter.
fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        let next = chars.peek();
        let splits = match c {
            '@' | '/' | ':' => next.is_some_and(|n| !n.is_whitespace()),
            '.' => next.is_some_and(|n| n.is_alphabetic()),
            _ => false,
        };
        if splits {
            out.push('\u{200b}');
        }
    }
    out
}

fn p(text: &str) -> Markup {
    html! { p style=(P) { (plain(text)) } }
}

fn link(href: &str, label: &str) -> Markup {
    html! { p style="margin:0" { a href=(href) style=(LINK) { (label) } } }
}

/// The email, as a whole document.
#[must_use]
pub fn email_html(v: &EmailView<'_>) -> String {
    let many = v.parts.len() > 1;
    let title = match v.parts {
        [one] => format!("{}: your week", one.name),
        all => format!("Your week across {} projects", all.len()),
    };
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                title { (title) }
            }
            body style="margin:0;padding:0" {
                table role="presentation" align="center" cellpadding="0" cellspacing="0" border="0" style=(TABLE) {
                    tr { td style=(CELL) {
                        h1 style=(H1) { (plain(&title)) }
                        @for x in v.parts { (part(v.base, x, many)) }
                        @if many { (link(&format!("{}/portfolio", v.base), "See all projects")) }
                        p style="margin:24px 0 0;padding:16px 0 0;border-top:2px solid #808080" { (v.why) }
                        @for x in v.parts {
                            (link(&format!("{}/p/{}/digest", v.base, x.id), &if many {
                                format!("The Digest page of {}", plain(x.name))
                            } else {
                                "The Digest page".to_owned()
                            }))
                        }
                    } }
                }
            }
        }
    }
    .into_string()
}

/// One project.
fn part(base: &str, x: &EmailPart<'_>, many: bool) -> Markup {
    let to = |page: &str| format!("{base}/p/{}/{page}", x.id);
    html! {
        @if many { h2 style=(H2) { (plain(x.name)) } }
        @if let Some(d) = x.digest {
            p style=(P) {
                "Week of " (day_words(d.week.days().0)) ", against the week before."
            }
            @if let Some(y) = x.yours { (yours(y, &to("handbook"))) }
            @if let Some(b) = &d.population { (self::p(&b.note)) }
            p style=(STORY) { (plain(&d.story.join(" "))) }
            (numbers(d))
            (to_decide(d, &to("actions")))
            (what_changed(d, &to))
            (what_people_said(d, &to("feedback")))
            (link(&to(&format!("digest?week={}", d.week.days().0)), "Open this week on its page"))
        } @else {
            (self::p("This week could not be computed."))
            (link(&format!("{base}/p/{}", x.id), "Open the project"))
        }
    }
}

/// The features the reader owns, first as in the text (D-206).
fn yours(y: &Yours, handbook: &str) -> Markup {
    html! {
        h3 style=(H3) { "Your features" }
        @for f in &y.features {
            p style=(P) {
                strong { (plain(&f.name)) } br;
                (plain(f.health.as_deref().unwrap_or("Its health could not be read right now.")))
                @for w in &f.week { " " (plain(w)) }
            }
            (link(&f.url, "Open this feature"))
        }
        @if y.more > 0 { (link(handbook, &format!("And {} more in the Handbook", y.more))) }
    }
}

/// The change of a measure in words: never by a colour.
fn moved(m: &Measure) -> String {
    match (m.moved(), m.clear) {
        (None, _) => String::new(),
        (Some(_), Some(false)) => ". No clear change".to_owned(),
        (Some(by), _) => format!(". {by}"),
    }
}

fn numbers(d: &Digest) -> Markup {
    html! {
        h3 style=(H3) { "The numbers" }
        @for m in &d.measures {
            p style=(P) {
                strong { (plain(&m.name)) } br;
                @match m.value() {
                    Some(now) => {
                        (now)
                        @if let Some(b) = m.value_before() { ", " (b) " before" }
                        (moved(m))
                    },
                    None => (m.note.unwrap_or("Not measured")),
                }
            }
        }
        @if !d.unread.is_empty() {
            (p(&format!("Could not be read: {}.", d.unread.join(", "))))
        }
    }
}

fn to_decide(d: &Digest, actions: &str) -> Markup {
    html! {
        h3 style=(H3) { "To decide" }
        @if let Some(w) = &d.decisions {
            @for t in &w.titles { (p(t)) }
            (link(actions, &if w.waiting == 1 { "Decide".to_owned() } else { format!("See the {}", w.waiting) }))
        } @else if not_read(d, "the decisions waiting") {
            (p("The decisions could not be read."))
        } @else {
            (p("Nothing waits for you."))
        }
        @if d.findings_unavailable.is_none() && d.last_analysis.is_none() { (p("Not analysed yet.")) }
    }
}

fn what_changed(d: &Digest, to: &dyn Fn(&str) -> String) -> Markup {
    let shipped = d.release_week.as_ref().map_or(0, |w| w.shipped);
    let more = shipped.saturating_sub(d.releases.len());
    let flags = d.rollouts.as_deref().unwrap_or_default();
    let alerts = d.alerts_open.as_deref().unwrap_or_default();
    let missing = ["the releases", "the flags changed", "the open alerts"]
        .iter()
        .any(|what| not_read(d, what));
    let nothing = d.releases.is_empty() && flags.is_empty() && alerts.is_empty();
    html! {
        h3 style=(H3) { "What changed" }
        @for (name, said) in &d.releases {
            p style=(P) { strong { (plain(name)) } br; (plain(said)) }
        }
        @if more > 0 { (p(&format!("And {more} more."))) }
        @if !d.releases.is_empty() { (link(&to("releases?env=production"), "See the releases")) }
        @for f in flags { p style=(P) { strong { (plain(&f.flag)) } br; "Flag " (f.words()) } }
        @if !flags.is_empty() { (link(&to("flags"), "See the flags")) }
        @for a in alerts {
            p style=(P) { strong { "Still open: " (plain(&a.cause)) } br; "Alert since " (a.since) }
        }
        @if !alerts.is_empty() { (link(&to("rules"), "See the alerts")) }
        @if nothing && !missing { (p("No release and no flag changed this week.")) }
        @if nothing && missing { (p("Some of it could not be read.")) }
    }
}

/// How many wrote, never what: a text is read on its page, signed in.
fn what_people_said(d: &Digest, feedback: &str) -> Markup {
    html! {
        h3 style=(H3) { "What people said" }
        @if let Some(f) = &d.feedback {
            p style=(P) {
                strong { (f.total) } " this week"
                @if let Some(m) = f.mean { ", " (format!("{m:.1}")) " of 5 on average" }
                ", " (f.low) " rated 1 or 2."
                @if let Some((k, n)) = &f.top { " Most about " (plain(k)) " (" (n) ")." }
            }
            (link(feedback, "Sign in to read them"))
        } @else if not_read(d, "the feedback") {
            (p("The feedback could not be read."))
        } @else {
            (p("Nobody sent feedback this week."))
        }
    }
}

#[cfg(test)]
#[path = "digest_email_tests.rs"]
mod tests;
