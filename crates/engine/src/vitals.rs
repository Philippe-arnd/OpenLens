//! Web Vitals explained (#408): one knowledge table (what each vital
//! means to a visitor, its thresholds, its likely causes and what to do,
//! most likely first) and the `vitals` command, which adds the measured
//! p75, the worst pages and, for LCP, the dominant cause.
//!
//! The thresholds are the public ones (web.dev, `docs/clean-room.md`), the
//! same the SDK rates with. The wording is our own. `docs/kpis.md` carries
//! [`markdown`] verbatim, and a test fails when they drift apart.

use openlens_featuremap::FeatureMap;
use openlens_query::QueryEngine;
use serde::Serialize;

use crate::ttfb::TtfbBreakdown;
use crate::vital_parts::{Attribution, Culprit, DeviceVital, PhaseShare};
use crate::{Filters, Result, Vital, float, int, text};

/// A likely cause of a poor vital and what fixes it.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Cause {
    /// Stable key (`server`, `load`, …).
    pub key: &'static str,
    /// The cause, in plain words.
    pub what: &'static str,
    /// What to do about it, most effective first.
    pub actions: &'static [&'static str],
}

/// One Web Vital in the knowledge table.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct VitalGuide {
    /// Short name: LCP, INP, CLS, FCP or TTFB.
    pub name: &'static str,
    /// Full name.
    pub title: &'static str,
    /// What the visitor feels, in plain words.
    pub feels: &'static str,
    /// `ms`, or empty for the unitless CLS score.
    pub unit: &'static str,
    /// At or below: good.
    pub good: f64,
    /// Above: poor (between the two: needs improvement).
    pub poor: f64,
    /// Whether the board ranks its worst pages and causes (part 1 of #408:
    /// LCP, INP and CLS).
    pub pages: bool,
    /// Likely causes, most likely first.
    pub causes: &'static [Cause],
}

/// The knowledge table, in the order the board lists the vitals.
pub const VITALS_GUIDE: &[VitalGuide] = &[
    VitalGuide {
        name: "LCP",
        title: "Largest Contentful Paint",
        feels: "How long until the main content (the largest image or block of text) is on screen: when the visitor feels the page has loaded.",
        unit: "ms",
        good: 2500.0,
        poor: 4000.0,
        pages: true,
        causes: &[
            Cause {
                key: "load",
                what: "The main image is found late: added by a script, lazy-loaded, or queued behind other downloads.",
                actions: &[
                    "Preload the main image (or put it in the HTML itself, not added by a script), do not lazy-load it, and give it fetchpriority=\"high\".",
                ],
            },
            Cause {
                key: "heavy",
                what: "The main image takes long to download.",
                actions: &[
                    "Make the main image lighter: a modern format, sized for the screen, served from a CDN with long caching.",
                ],
            },
            Cause {
                key: "render",
                what: "Styles and scripts keep the browser from drawing the page.",
                actions: &[
                    "Inline the styles the first screen needs and defer the scripts it does not need.",
                    "Render the first screen on the server instead of in the browser.",
                ],
            },
            Cause {
                key: "server",
                what: "The server is slow to send the first byte of the page.",
                actions: &[
                    "Cache the page's HTML (or put a CDN in front of it), remove redirects, and speed up the server work behind the page.",
                ],
            },
        ],
    },
    VitalGuide {
        name: "INP",
        title: "Interaction to Next Paint",
        feels: "How long the page takes to show a response after a click, tap or key press, for about the slowest interaction of the visit: lag.",
        unit: "ms",
        good: 200.0,
        poor: 500.0,
        pages: true,
        causes: &[
            Cause {
                key: "busy",
                what: "The page is busy running scripts when the visitor acts.",
                actions: &[
                    "Split long scripts into small tasks that hand control back to the browser, and load third-party scripts later.",
                ],
            },
            Cause {
                key: "handlers",
                what: "The code that answers a click or key press does too much at once.",
                actions: &[
                    "Make the visible change first and move the rest of the work after the next paint (or to a worker).",
                ],
            },
            Cause {
                key: "render",
                what: "Drawing the next frame takes long.",
                actions: &[
                    "Keep the page's DOM small, do not read layout right after changing styles, and skip rendering off-screen content (content-visibility).",
                ],
            },
        ],
    },
    VitalGuide {
        name: "CLS",
        title: "Cumulative Layout Shift",
        feels: "How much the content jumps while the visitor reads, over the worst burst of shifts: the reason people click the wrong thing.",
        unit: "",
        good: 0.1,
        poor: 0.25,
        pages: true,
        causes: &[
            Cause {
                key: "media",
                what: "Images, videos, ads or embeds arrive without space kept for them.",
                actions: &[
                    "Give every image, video and iframe a width and height (or a CSS aspect-ratio), and keep space for ads and embeds.",
                ],
            },
            Cause {
                key: "injected",
                what: "Content is inserted above what the visitor is reading (banners, late results).",
                actions: &[
                    "Keep the space before the content arrives, or insert it below the visible part or only after a visitor action.",
                ],
            },
            Cause {
                key: "fonts",
                what: "Web fonts swap in and re-flow the text.",
                actions: &[
                    "Preload the main fonts and pick a fallback font of the same size (or font-display: optional).",
                ],
            },
            Cause {
                key: "animation",
                what: "Animations move elements by changing their position or size.",
                actions: &["Animate with transform and opacity only."],
            },
        ],
    },
    VitalGuide {
        name: "FCP",
        title: "First Contentful Paint",
        feels: "How long until anything at all (text, an image, a background) appears: the time the visitor stares at a blank screen.",
        unit: "ms",
        good: 1800.0,
        poor: 3000.0,
        pages: false,
        causes: &[
            Cause {
                key: "blocking",
                what: "Styles and scripts in the page head block the first paint.",
                actions: &[
                    "Inline the critical styles, defer or async the scripts, and drop the CSS the page does not use.",
                ],
            },
            Cause {
                key: "server",
                what: "The first byte of the page arrives late.",
                actions: &["Speed up the server response first (see TTFB)."],
            },
            Cause {
                key: "fonts",
                what: "Text stays invisible until the web fonts load.",
                actions: &[
                    "Preload the main fonts and show a fallback font meanwhile (font-display: swap).",
                ],
            },
        ],
    },
    VitalGuide {
        name: "TTFB",
        title: "Time to First Byte",
        feels: "How long until the server starts answering the page request: everything else on the page waits for it.",
        unit: "ms",
        good: 800.0,
        poor: 1800.0,
        pages: false,
        causes: &[
            Cause {
                key: "server",
                what: "The server does slow work (database, rendering) before it answers.",
                actions: &[
                    "Cache the page's HTML or the slow queries behind it, and measure where the server time goes.",
                ],
            },
            Cause {
                key: "distance",
                what: "Visitors are far from the server.",
                actions: &["Serve the pages from a CDN or a region closer to the visitors."],
            },
            Cause {
                key: "redirects",
                what: "Redirects run before the page.",
                actions: &[
                    "Link straight to the final address (no http to https or trailing-slash hops).",
                ],
            },
            Cause {
                key: "connection",
                what: "Setting up the connection (DNS, TCP, TLS) takes long: visitors arrive on a cold connection.",
                actions: &[
                    "Keep connections and TLS sessions alive longer, give DNS records a longer lifetime, and serve over HTTP/3 or from a CDN near the visitors. Not the app's code.",
                ],
            },
            Cause {
                key: "network",
                what: "The visitors' own network is slow (a mobile or weak connection).",
                actions: &[
                    "Nothing in the app to fix: make the first screen lighter so it shows fast on slow networks.",
                ],
            },
            Cause {
                key: "proxy",
                what: "The time goes in front of the app (proxy, load balancer), while the app's own routes answer fast.",
                actions: &[
                    "Check the proxy's buffering, its TLS termination and its connection to the app (a cold upstream connection or a sleeping container).",
                ],
            },
        ],
    },
];

/// Worst pages listed per vital.
pub const WORST_PAGES: usize = 5;

/// From this share of LCP spent waiting for the first byte (on the same
/// pages), the first byte is the dominant cause: more than half of the
/// wait. Its own cause comes from TTFB's breakdown (#1007).
pub const SERVER_SHARE: f64 = 0.5;

/// The rating of a vital measured fewer than
/// [`crate::insights::MIN_GROUP`] times over the 7 days: too few to rate,
/// so no cause and no action are claimed (#1007).
pub const TOO_FEW: &str = "too_few";

/// LCP's lead cause when the first byte is most of it and TTFB's breakdown
/// does not say where its time went (an SDK without the parts, or too few
/// slow first bytes): the first byte is slow, no cause behind it named.
pub static FIRST_BYTE: Cause = Cause {
    key: "first_byte",
    what: "The first byte of the page arrives late; where its time goes is not measured yet.",
    actions: &[
        "Find where the first byte's time goes before changing the page: see TTFB, which splits it into the connection, redirects and the server once the browser SDK sends its parts.",
    ],
};

/// The entry of the knowledge table for a vital.
pub fn vitals_guide(name: &str) -> Option<&'static VitalGuide> {
    VITALS_GUIDE.iter().find(|g| g.name == name)
}

/// good / needs-improvement / poor, or `unknown` for a name not in the
/// table.
pub fn rating(name: &str, v: f64) -> &'static str {
    let Some(g) = vitals_guide(name) else {
        return "unknown";
    };
    if v <= g.good {
        "good"
    } else if v <= g.poor {
        "needs-improvement"
    } else {
        "poor"
    }
}

/// A vital's value for people: `2.5 s`, `180 ms`, or `0.12` for CLS.
pub fn show(name: &str, v: f64) -> String {
    match vitals_guide(name).map(|g| g.unit) {
        Some("") => format!("{v:.2}"),
        _ if v >= 1000.0 => format!("{:.1} s", v / 1000.0),
        _ => format!("{v:.0} ms"),
    }
}

/// One page's p75 for one vital.
#[derive(Debug, Clone, Serialize)]
pub struct PageVital {
    /// LCP, INP, CLS or TTFB.
    pub name: String,
    /// The event's path.
    pub path: String,
    /// p75 on this page.
    pub p75: f64,
    /// Measurements on this page.
    pub samples: i64,
    /// good / needs-improvement / poor.
    pub rating: &'static str,
}

/// The cause that weighs most, when the data shows one: from the part
/// of the vital that weighs most when the SDK sends the parts (#467), else,
/// for LCP, from the share of TTFB on the same pages.
#[derive(Debug, Clone, Serialize)]
pub struct Dominant {
    /// Key of the cause in the table.
    pub cause: &'static str,
    /// The cause, in plain words.
    pub what: &'static str,
    /// The part of the vital that weighs most in its slow measurements.
    pub phase: Option<PhaseShare>,
    /// Without parts: mean share of LCP spent waiting for the first byte, 0-1.
    pub ttfb_share: Option<f64>,
    /// Without parts: pages where both LCP and TTFB were measured.
    pub pages: usize,
    /// The element most often behind the slow measurements, when known.
    pub element: Option<String>,
}

/// A vital explained: the table entry, the measure and what to do.
#[derive(Debug, Clone, Serialize)]
pub struct VitalReport {
    /// LCP, INP, CLS, FCP or TTFB.
    pub name: &'static str,
    /// Full name.
    pub title: &'static str,
    /// What the visitor feels.
    pub feels: &'static str,
    /// `ms`, or empty for CLS.
    pub unit: &'static str,
    /// Good at or below.
    pub good: f64,
    /// Poor above.
    pub poor: f64,
    /// p75 over the last 7 days, when measured.
    pub p75: Option<f64>,
    /// good / needs-improvement / poor, `not measured`, or `too_few`
    /// under [`crate::insights::MIN_GROUP`] measurements (no cause, no
    /// action then).
    pub rating: &'static str,
    /// Measurements behind the p75.
    pub samples: i64,
    /// Worst pages at p75 (LCP, INP, CLS; pages with enough measurements).
    pub worst_pages: Vec<PageVital>,
    /// The dominant cause (LCP and INP from their parts; LCP also when
    /// TTFB is measured on its worst pages).
    pub dominant_cause: Option<Dominant>,
    /// The elements most often behind slow measurements on the worst pages
    /// (LCP, INP, CLS; SDK attribution, #467).
    pub elements: Vec<Culprit>,
    /// p75 per device class (phone, tablet, desktop), slowest first, then
    /// `unknown` for measurements without a device class (#1008); only
    /// classes with enough measurements.
    pub devices: Vec<DeviceVital>,
    /// Measurements left out of `devices` (classes with too few), so a
    /// partial split reads as one. 0 when `devices` is empty.
    pub devices_left_out: i64,
    /// The likely cause in one sentence: the part, the element and the page
    /// when known.
    pub likely_cause: Option<String>,
    /// Likely causes, most likely first (the dominant one leads).
    pub causes: Vec<&'static str>,
    /// What to do, in the order of the causes.
    pub actions: Vec<&'static str>,
    /// TTFB: where the time of its slow measurements went (#958), `None`
    /// for the other vitals or without a slow one.
    pub ttfb: Option<TtfbBreakdown>,
}

impl VitalReport {
    /// The first thing to do.
    pub fn first_action(&self) -> Option<&'static str> {
        self.actions.first().copied()
    }
}

/// A first paint this long after the first byte is a page that loaded in a
/// background tab and painted only when shown, not a visitor waiting
/// (#956). SDKs from before the fix still send it: LCP whose render delay
/// (else its value, for an SDK without the parts) is longer, and FCP (no
/// parts) longer than this are left out of every p75.
pub const PAINTED_WHEN_SHOWN_MS: f64 = 60_000.0;

/// The `$vital` rows that count: not an FCP or LCP painted only when a
/// background tab was shown ([`PAINTED_WHEN_SHOWN_MS`]). A condition on the
/// typed columns of the events view.
pub(crate) fn waited() -> String {
    let ms = PAINTED_WHEN_SHOWN_MS;
    format!(
        "NOT coalesce((vital_name = 'LCP' AND coalesce(vital_render_delay, vital_value) > {ms}) \
         OR (vital_name = 'FCP' AND vital_value > {ms}), false)"
    )
}

/// The values of every `$vital` over the last 7 days: `name`, `v`, `path`,
/// from the typed columns (#449).
fn values(src: &str, w7: &str) -> String {
    format!(
        "SELECT vital_name AS name, vital_value AS v, path \
         FROM {src} WHERE {w7} AND event = '$vital' AND {}",
        waited()
    )
}

/// p75 and samples per vital (the board's Web Vitals card).
pub(crate) fn p75_sql(src: &str, w7: &str) -> String {
    format!(
        "SELECT name, approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples FROM ({}) x \
         WHERE name IS NOT NULL AND v IS NOT NULL GROUP BY name ORDER BY name",
        values(src, w7)
    )
}

/// The worst pages at p75 of LCP, INP and CLS (at most [`WORST_PAGES`]
/// each, with enough measurements), plus TTFB on LCP's worst pages.
fn pages_sql(src: &str, w7: &str) -> String {
    let min = crate::insights::MIN_GROUP;
    format!(
        "WITH g AS (SELECT name, path, approx_percentile_cont(v, 0.75) AS p75, count(*) AS samples \
           FROM ({}) x WHERE name IN ('LCP', 'INP', 'CLS', 'TTFB') AND v IS NOT NULL AND path IS NOT NULL \
           GROUP BY name, path HAVING count(*) >= {min}) \
         SELECT * FROM (SELECT name, path, p75, samples FROM g WHERE name = 'LCP' ORDER BY p75 DESC, path LIMIT {WORST_PAGES}) l \
         UNION ALL SELECT * FROM (SELECT name, path, p75, samples FROM g WHERE name = 'INP' ORDER BY p75 DESC, path LIMIT {WORST_PAGES}) i \
         UNION ALL SELECT * FROM (SELECT name, path, p75, samples FROM g WHERE name = 'CLS' ORDER BY p75 DESC, path LIMIT {WORST_PAGES}) c \
         UNION ALL SELECT name, path, p75, samples FROM g WHERE name = 'TTFB' AND path IN \
           (SELECT path FROM g WHERE name = 'LCP' ORDER BY p75 DESC, path LIMIT {WORST_PAGES})",
        values(src, w7)
    )
}

/// The rows of [`pages_sql`], over a source already filtered by `f`'s
/// parameters.
pub(crate) async fn pages(
    q: &QueryEngine,
    project: &str,
    src: &str,
    f: &Filters,
) -> Result<Vec<PageVital>> {
    let rows = q.sql(project, &pages_sql(src, &f.clause(7)?)).await?.rows;
    Ok(rows
        .iter()
        .filter_map(|r| {
            let name = text(r, "name")?;
            let p75 = float(r, "p75");
            Some(PageVital {
                rating: rating(&name, p75),
                path: text(r, "path")?,
                samples: int(r, "samples"),
                name,
                p75,
            })
        })
        .collect())
}

/// The dominant cause: the heaviest part of the slow measurements when the
/// SDK sent the parts, else for LCP the share of TTFB on the pages where
/// both were measured.
fn dominant(g: &VitalGuide, pages: &[PageVital], attr: &Attribution) -> Option<Dominant> {
    if g.name == "TTFB" {
        // From the breakdown only: without the parts, no cause is claimed.
        let key = attr.ttfb.as_ref()?.cause_key()?;
        let cause = g.causes.iter().find(|c| c.key == key)?;
        return Some(Dominant {
            cause: cause.key,
            what: cause.what,
            phase: None,
            ttfb_share: None,
            pages: 0,
            element: None,
        });
    }
    let element = attr.elements(g.name).first().map(|c| c.element.clone());
    if let Some((phase, share)) = attr.dominant_phase(g.name) {
        let cause = g.causes.iter().find(|c| c.key == phase.cause)?;
        return Some(Dominant {
            cause: cause.key,
            what: cause.what,
            phase: Some(share),
            ttfb_share: None,
            pages: 0,
            element,
        });
    }
    let mut d = ttfb_dominant(g, pages, attr.ttfb.as_ref())?;
    d.element = element;
    Some(d)
}

/// TTFB's causes in the knowledge table.
fn ttfb_causes() -> &'static [Cause] {
    vitals_guide("TTFB").map(|t| t.causes).unwrap_or_default()
}

/// A cause by key: the vital's own first, then TTFB's (LCP's first byte,
/// #1007), then [`FIRST_BYTE`].
fn cause_by_key(g: &VitalGuide, key: &str) -> Option<&'static Cause> {
    g.causes
        .iter()
        .chain(ttfb_causes().iter())
        .chain(std::iter::once(&FIRST_BYTE))
        .find(|c| c.key == key)
}

/// Why LCP's first byte is slow: the leading cause of TTFB's breakdown
/// (connection, redirects, the server side…) when it names one, else
/// [`FIRST_BYTE`], which names no cause (#1007).
fn first_byte(g: &VitalGuide, t: Option<&TtfbBreakdown>) -> &'static Cause {
    t.and_then(TtfbBreakdown::cause_key)
        .and_then(|k| cause_by_key(g, k))
        .unwrap_or(&FIRST_BYTE)
}

/// LCP's dominant cause, from the share of TTFB in LCP on the pages where
/// both were measured (any SDK); when the first byte weighs most, its cause
/// is the one TTFB's breakdown names.
fn ttfb_dominant(
    g: &VitalGuide,
    pages: &[PageVital],
    ttfb: Option<&TtfbBreakdown>,
) -> Option<Dominant> {
    if g.name != "LCP" {
        return None;
    }
    // The pages that make LCP slow decide; a fast page with a relatively
    // large TTFB share must not dilute them. Without such a page, all count.
    let lcp: Vec<&PageVital> = pages
        .iter()
        .filter(|p| p.name == "LCP" && p.p75 > 0.0)
        .collect();
    let slow: Vec<&PageVital> = lcp.iter().copied().filter(|p| p.rating != "good").collect();
    let shares: Vec<f64> = if slow.is_empty() { lcp } else { slow }
        .into_iter()
        .filter_map(|lcp| {
            let ttfb = pages
                .iter()
                .find(|t| t.name == "TTFB" && t.path == lcp.path)?;
            Some((ttfb.p75 / lcp.p75).clamp(0.0, 1.0))
        })
        .collect();
    if shares.is_empty() {
        return None;
    }
    let share = shares.iter().sum::<f64>() / shares.len() as f64;
    let cause = if share >= SERVER_SHARE {
        first_byte(g, ttfb)
    } else {
        g.causes.iter().find(|c| c.key == "load")?
    };
    Some(Dominant {
        cause: cause.key,
        what: cause.what,
        phase: None,
        ttfb_share: Some(share),
        pages: shares.len(),
        element: None,
    })
}

/// One sentence: the part that weighs most, the element and its page.
fn likely(g: &VitalGuide, d: Option<&Dominant>, elements: &[Culprit]) -> Option<String> {
    let mut s = match d {
        Some(Dominant {
            phase: Some(p),
            what,
            ..
        }) => format!(
            "{} is {} of {} in its slow measurements: {}",
            capital(p.label),
            pct(p.share),
            g.name,
            lower(what)
        ),
        Some(Dominant {
            ttfb_share: Some(t),
            what,
            ..
        }) => format!(
            "The first byte is {} of {} on its worst pages: {}",
            pct(*t),
            g.name,
            lower(what)
        ),
        _ => String::new(),
    };
    if let Some(c) = elements.first() {
        if !s.is_empty() {
            s.push(' ');
        }
        let kind = c
            .kind
            .as_deref()
            .map_or_else(String::new, |k| format!(" ({k})"));
        let res = c
            .resource
            .as_deref()
            .map_or_else(String::new, |r| format!(", {r}"));
        s.push_str(&format!(
            "The element most often behind slow measurements is {}{kind}{res} on {}.",
            c.element, c.path
        ));
    }
    (!s.is_empty()).then_some(s)
}

fn pct(r: f64) -> String {
    format!("{:.0}%", r * 100.0)
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn lower(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_lowercase().chain(c).collect())
}

/// Explain the vitals: every vital of the table, or with `not_good` only
/// the measured ones rated needs-improvement or poor. A vital measured
/// fewer than [`crate::insights::MIN_GROUP`] times is rated [`TOO_FEW`],
/// with no cause, no likely cause and no action (#1007).
pub fn explain(
    vitals: &[Vital],
    pages: &[PageVital],
    attr: &Attribution,
    not_good: bool,
) -> Vec<VitalReport> {
    VITALS_GUIDE
        .iter()
        .filter_map(|g| {
            let measured = vitals.iter().find(|v| v.name == g.name);
            let rating = match measured {
                None => "not measured",
                Some(v) if v.samples < crate::insights::MIN_GROUP => TOO_FEW,
                Some(v) => rating(g.name, v.p75),
            };
            if not_good && matches!(rating, "good" | "not measured" | "too_few") {
                return None;
            }
            let rated = rating != TOO_FEW;
            let mut worst: Vec<PageVital> = if g.pages {
                pages.iter().filter(|p| p.name == g.name).cloned().collect()
            } else {
                Vec::new()
            };
            worst.sort_by(|a, b| b.p75.total_cmp(&a.p75).then_with(|| a.path.cmp(&b.path)));
            worst.truncate(WORST_PAGES);
            let dominant = if rated {
                dominant(g, pages, attr)
            } else {
                None
            };
            let elements = if g.pages && rated {
                attr.elements(g.name)
            } else {
                Vec::new()
            };
            let (devices, devices_left_out) = if g.pages {
                attr.device_split(g.name)
            } else {
                (Vec::new(), 0)
            };
            let mut causes: Vec<&'static Cause> = if rated {
                g.causes.iter().collect()
            } else {
                Vec::new()
            };
            if let Some(d) = &dominant {
                // LCP's first byte may lead with a cause of TTFB's (#1007).
                if !causes.iter().any(|c| c.key == d.cause) {
                    causes.extend(cause_by_key(g, d.cause));
                }
                causes.sort_by_key(|c| c.key != d.cause);
            }
            Some(VitalReport {
                name: g.name,
                title: g.title,
                feels: g.feels,
                unit: g.unit,
                good: g.good,
                poor: g.poor,
                p75: measured.map(|v| v.p75),
                rating,
                samples: measured.map_or(0, |v| v.samples),
                worst_pages: worst,
                likely_cause: if !rated {
                    None
                } else if g.name == "TTFB" {
                    attr.ttfb.as_ref().map(TtfbBreakdown::sentence)
                } else {
                    likely(g, dominant.as_ref(), &elements)
                },
                ttfb: if g.name == "TTFB" && rated {
                    attr.ttfb.clone()
                } else {
                    None
                },
                devices,
                devices_left_out,
                elements,
                dominant_cause: dominant,
                actions: causes
                    .iter()
                    .flat_map(|c| c.actions.iter().copied())
                    .collect(),
                causes: causes.iter().map(|c| c.what).collect(),
            })
        })
        .collect()
}

/// The `vitals` command: every Web Vital of the last 7 days with its p75,
/// rating, thresholds, worst pages and ranked actions.
pub async fn vitals(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
) -> Result<Vec<VitalReport>> {
    let q = &q.with_params(&f.params()?);
    let src = crate::source(map);
    let w7 = f.clause(7)?;
    let p75 = p75_sql(&src, &w7);
    let (overall, pages, attr) = futures::join!(
        q.sql(project, &p75),
        pages(q, project, &src, f),
        crate::vital_parts::attribution(q, project, &src, f)
    );
    let measured: Vec<Vital> = overall?
        .rows
        .iter()
        .filter_map(|r| {
            let name = text(r, "name")?;
            let p75 = float(r, "p75");
            Some(Vital {
                rating: rating(&name, p75).into(),
                name,
                p75,
                samples: int(r, "samples"),
            })
        })
        .collect();
    Ok(explain(&measured, &pages?, &attr?, false))
}

/// The Web Vitals section of `docs/kpis.md`, generated from the table.
pub fn markdown() -> String {
    let mut s = String::from(
        "### Web Vitals explained\n\n\
         Generated from `crates/engine/src/vitals.rs`; a test fails when this section and the table differ. \
         The board, Ask and the `vitals` MCP tool all read the same table.\n\n\
         | Vital | What the visitor feels | Good | Poor |\n| --- | --- | --- | --- |\n",
    );
    for g in VITALS_GUIDE {
        s.push_str(&format!(
            "| **{}** ({}) | {} | ≤ {} | > {} |\n",
            g.name,
            g.title,
            g.feels,
            show(g.name, g.good),
            show(g.name, g.poor)
        ));
    }
    s.push_str(&format!(
        "\nA vital that is not good opens *Why and what to do* on the board: for LCP, INP and CLS, the worst pages at p75 \
         (pages with at least {} measurements in the last 7 days), then the causes and actions below, most likely first. \
         For LCP, when TTFB is measured on the same pages and is more than half of LCP, the cause TTFB's breakdown names \
         (the connection, redirects, the server side…) comes first, else that the first byte is slow, with no cause named. \
         A vital measured fewer than {} times is too few to rate: no cause and no action.\n\n\
         The SDK also says where each vital comes from (raw facts, no text): the element (a short CSS selector), \
         LCP's resource path and four parts, INP's interaction type and three parts, the element that moved most for CLS, \
         and the device class. When at least {} slow measurements of the worst pages carry the parts, the part that weighs \
         most picks the cause, and the elements most often behind them are listed:\n\n",
        crate::insights::MIN_GROUP,
        crate::insights::MIN_GROUP,
        crate::insights::MIN_GROUP
    ));
    for p in crate::vital_parts::PHASES {
        let what = vitals_guide(p.vital)
            .and_then(|g| g.causes.iter().find(|c| c.key == p.cause))
            .map_or("", |c| c.what);
        s.push_str(&format!("- {} {}: {}\n", p.vital, p.label, what));
    }
    for g in VITALS_GUIDE {
        s.push_str(&format!(
            "\n**{}: likely causes and what to do**\n\n",
            g.name
        ));
        for (i, c) in g.causes.iter().enumerate() {
            s.push_str(&format!("{}. {} {}\n", i + 1, c.what, c.actions.join(" ")));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn vital(name: &str, p75: f64) -> Vital {
        Vital {
            name: name.into(),
            p75,
            rating: rating(name, p75).into(),
            samples: 50,
        }
    }

    fn page(name: &str, path: &str, p75: f64) -> PageVital {
        PageVital {
            name: name.into(),
            path: path.into(),
            p75,
            samples: 20,
            rating: rating(name, p75),
        }
    }

    /// The doc carries the generated section verbatim.
    #[test]
    fn kpis_doc_matches_the_table() {
        let doc = include_str!("../../../docs/kpis.md");
        assert!(
            doc.contains(&markdown()),
            "docs/kpis.md's Web Vitals section drifted from vitals.rs: paste markdown() in"
        );
    }

    /// The SDK rates with the same thresholds as the engine.
    #[test]
    fn sdk_thresholds_match_the_table() {
        let sdk = include_str!("../../../sdk/js/src/vitals.ts");
        for g in VITALS_GUIDE {
            let line = format!("{}: [{}, {}]", g.name, g.good, g.poor);
            assert!(sdk.contains(&line), "SDK thresholds differ for {line}");
        }
    }

    /// Slow first bytes, each with its parts, all on cold connections.
    fn cold_connections() -> Attribution {
        let cold = crate::ttfb::Sample {
            ttfb: 2500.0,
            wait: Some(5.0),
            dns: Some(300.0),
            connect: Some(2100.0),
            server: Some(20.0),
            ..Default::default()
        };
        let samples = vec![cold; 20];
        Attribution {
            ttfb: TtfbBreakdown::of(&samples),
            ..Default::default()
        }
    }

    #[test]
    fn the_first_byte_leads_when_it_is_most_of_lcp() {
        let v = [vital("LCP", 6000.0)];
        let slow_first_byte = [page("LCP", "/a", 6000.0), page("TTFB", "/a", 4000.0)];
        let slow_image = [page("LCP", "/a", 6000.0), page("TTFB", "/a", 500.0)];
        let first = &explain(&v, &slow_first_byte, &Attribution::default(), true)[0];
        let image = &explain(&v, &slow_image, &Attribution::default(), true)[0];
        // No TTFB breakdown: the first byte is slow, the server not blamed.
        let d = first.dominant_cause.as_ref().unwrap();
        assert_eq!(d.cause, FIRST_BYTE.key);
        assert!(!d.what.contains("server"), "{}", d.what);
        assert!(
            !first.likely_cause.as_deref().unwrap().contains("server"),
            "{first:?}"
        );
        assert_ne!(first.first_action(), image.first_action());
        assert_eq!(
            image.dominant_cause.as_ref().unwrap().cause,
            "load",
            "the wait is after the first byte"
        );
        // Without TTFB on the same pages, no cause is claimed.
        let alone = &explain(
            &v,
            &[page("LCP", "/a", 6000.0)],
            &Attribution::default(),
            true,
        )[0];
        assert!(alone.dominant_cause.is_none());
    }

    /// TTFB's breakdown says the connection: LCP's first byte says so too,
    /// instead of blaming the server (#1007).
    #[test]
    fn lcp_takes_its_first_byte_cause_from_the_ttfb_breakdown() {
        let v = [vital("LCP", 6000.0), vital("TTFB", 4000.0)];
        let pages = [page("LCP", "/a", 6000.0), page("TTFB", "/a", 4000.0)];
        let why = explain(&v, &pages, &cold_connections(), true);
        let cause = |n: &str| {
            why.iter()
                .find(|r| r.name == n)
                .and_then(|r| r.dominant_cause.as_ref())
                .map(|d| d.cause)
        };
        assert_eq!(cause("LCP"), cause("TTFB"), "{why:?}");
        assert_eq!(cause("LCP"), Some("connection"));
        let lcp = why.iter().find(|r| r.name == "LCP").unwrap();
        let ttfb = why.iter().find(|r| r.name == "TTFB").unwrap();
        assert_eq!(lcp.first_action(), ttfb.first_action());
    }

    /// Under the floor a vital is too few to rate: no cause, no action, and
    /// the board does not explain it (#1007).
    #[test]
    fn a_vital_on_too_few_measurements_claims_nothing() {
        let few = Vital {
            samples: crate::insights::MIN_GROUP - 1,
            ..vital("CLS", 0.4)
        };
        let enough = Vital {
            samples: crate::insights::MIN_GROUP,
            ..vital("CLS", 0.4)
        };
        let r = &explain(
            std::slice::from_ref(&few),
            &[],
            &Attribution::default(),
            false,
        )
        .into_iter()
        .find(|r| r.name == "CLS")
        .unwrap();
        assert_eq!(r.rating, TOO_FEW);
        assert!(r.p75.is_some());
        assert!(r.dominant_cause.is_none() && r.likely_cause.is_none());
        assert!(r.actions.is_empty() && r.causes.is_empty());
        assert!(explain(&[few], &[], &Attribution::default(), true).is_empty());
        let rated = &explain(&[enough], &[], &Attribution::default(), true)[0];
        assert_eq!(rated.rating, "poor");
        assert!(!rated.actions.is_empty());
    }

    #[test]
    fn only_vitals_that_are_not_good_are_explained_on_the_board() {
        let v = [vital("LCP", 1000.0), vital("CLS", 0.4)];
        let why = explain(&v, &[], &Attribution::default(), true);
        assert!(why.iter().all(|r| r.name == "CLS"), "{why:?}");
        assert!(explain(&v, &[], &Attribution::default(), false).len() > why.len());
    }

    #[test]
    fn worst_pages_come_first_and_are_bounded() {
        let v = [vital("INP", 900.0)];
        let mut pages: Vec<PageVital> = (0..9)
            .map(|i| page("INP", &format!("/p{i}"), 100.0 * f64::from(i)))
            .collect();
        pages.push(page("LCP", "/x", 9999.0));
        let r = &explain(&v, &pages, &Attribution::default(), true)[0];
        assert!(r.worst_pages.len() <= WORST_PAGES);
        assert!(r.worst_pages.iter().all(|p| p.name == "INP"));
        assert!(r.worst_pages[0].p75 > r.worst_pages[1].p75);
    }
}
