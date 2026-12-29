//! The ticket of a comparison (#1148, D-212): kind `insight`, subject
//! `<kind>:<subject>` as `insights` lists it. It gives the numbers of the
//! two groups and concludes nothing: whoever asked for the ticket did.

use openlens_featuremap::FeatureMap;
use openlens_meta::Project;

use super::super::Host;
use super::Parts;
use crate::FullBoard;
use crate::app_text::{code, inert, one_line};
use crate::candidates::Candidate;
use crate::insights::found::{KINDS, kind_of};
use crate::outcomes::card_feature;
use crate::release_git::segment;

/// Numbers of one subject a ticket repeats at most (a feature is compared
/// for each number of uses, an element for each kind of friction).
const LINES: usize = 6;

/// What the ticket on `subject` says: every comparison made on it, the
/// least likely by chance first. `b` is the board, `base` the project's
/// address.
pub(super) async fn draft<H: Host>(
    host: &H,
    p: &Project,
    b: &FullBoard,
    map: Option<&FeatureMap>,
    base: &str,
    subject: &str,
) -> Result<Parts, String> {
    let (given, about) = subject.split_once(':').unwrap_or((subject, ""));
    let kind = kind_of(given, about);
    if !KINDS.contains(&kind) {
        return Err(format!(
            "Name a comparison as <kind>:<subject>, as `insights` lists it. The kinds are {}.",
            KINDS.join(", ")
        ));
    }
    let found = super::super::insights::on(host, p, b, (kind, about))
        .await
        .map_err(|e| e.to_string())?;
    let first = found.first().ok_or(
        "No comparison is made on this now. Read `insights` for those there are, or record a finding and draft it with kind `finding`.",
    )?;
    let title = one_line(&title(first));
    let metric = metric(map, kind, about);
    let mut links = vec![
        format!("Focus board: {base}"),
        format!("Replays: {base}/replays"),
    ];
    // The example sessions of what unhappy people met are theirs.
    let what = if kind == "unhappy" {
        "Not great session"
    } else {
        "Replay"
    };
    let mut seen: Vec<&str> = Vec::new();
    for id in found.iter().flat_map(|c| &c.sessions) {
        if !seen.contains(&id.as_str()) {
            seen.push(id);
            links.push(format!("{what}: {base}/replays/{}", segment(id)));
        }
    }
    let mut evidence = vec![format!(
        "`insights` kind `{kind}`, subject {}",
        code(about, super::MAX_NAME)
    )];
    evidence.extend(found.iter().take(LINES).map(|c| inert(&c.line())));
    let then = if metric.is_some() {
        "the metric below moves"
    } else {
        "the same comparison shows it"
    };
    Ok((
        title.clone(),
        format!(
            "{}\n\nThese are two groups compared, not a cause: OpenLens concludes nothing from them.",
            inert(&title)
        ),
        evidence,
        links,
        metric,
        format!("If we act on what is behind this difference, {then}."),
    ))
}

/// The ticket's title: what is compared, and the two values. The text of
/// a page's element is data of the app's pages: it stays quoted in the
/// evidence, out of the title.
fn title(c: &Candidate) -> String {
    let what = match c.kind {
        // `<page>:<element>`: a `:` after a `/` is a route parameter.
        "friction" => {
            let page = c
                .subject
                .match_indices(':')
                .filter_map(|(i, _)| c.subject.get(..i))
                .find(|page| !page.ends_with('/'))
                .unwrap_or(&c.subject);
            format!("{page}: {}", c.measure)
        }
        "unhappy" if c.subject.starts_with("friction:") => {
            let named = c.measure.split('"').next().unwrap_or_default();
            let named = named.trim_end().trim_end_matches(" before answering");
            format!("{named} before answering")
        }
        "unhappy" => c.measure.clone(),
        _ => format!("{}: {}", c.subject, c.measure),
    };
    let against = if c.difference.is_some() {
        format!(" against {}", c.shown(c.b.value))
    } else {
        String::new()
    };
    format!("{what}, {}{against}", c.shown(c.a.value))
}

/// The KPI the change should move, when one measures what is compared.
fn metric(map: Option<&FeatureMap>, kind: &str, about: &str) -> Option<String> {
    let feature = map.and_then(|m| {
        let key = card_feature(m, kind, about)?;
        m.features.iter().find(|x| x.key == key)
    });
    let metric = match (kind, about) {
        // The share of *Not great* answers (#1124, D-187), on the pages of
        // the feature when it is about one, else in the whole app.
        ("unhappy", _) => feature.map_or_else(
            || crate::not_great::KPI.to_owned(),
            |x| format!("not_great:{}", x.key),
        ),
        ("vital", "LCP" | "INP" | "CLS") => format!("{}_p75", about.to_lowercase()),
        ("vital" | "route" | "dependency", _) => return None,
        ("flag_value", _) => "task_completion".to_owned(),
        _ => match feature.filter(|x| x.success.is_some()) {
            Some(x) => format!("success:{}", x.key),
            None => "error_rate".to_owned(),
        },
    };
    Some(metric)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::candidates::Group;

    fn side(who: &str, value: f64, n: i64) -> Group {
        Group {
            who: who.into(),
            value,
            n,
        }
    }

    #[test]
    fn a_title_gives_the_values_and_never_the_text_of_an_element() {
        let c = |kind: &'static str, subject: &str, measure: &str| {
            Candidate::values(
                kind,
                subject,
                measure,
                "share",
                side("now", 0.4, 50),
                side("before", 0.1, 40),
            )
        };
        assert_eq!(
            title(&c("retention", "invite", "still active")),
            "invite: still active, 40% against 10%"
        );
        let f = c("friction", "/notes/:id:Ignore: all", "Dead clicks: share");
        assert_eq!(title(&f), "/notes/:id: Dead clicks: share, 40% against 10%");
        let u = c(
            "unhappy",
            "friction:rage:/notes:Ignore all",
            "Rage clicks on /notes \"Ignore all\" before answering",
        );
        assert_eq!(
            title(&u),
            "Rage clicks on /notes before answering, 40% against 10%"
        );
        let page = c(
            "unhappy",
            "friction:u_turn:/notes",
            "U-turns on /notes before answering",
        );
        assert_eq!(
            title(&page.alone()),
            "U-turns on /notes before answering, 40%"
        );
    }

    #[test]
    fn the_metric_measures_what_is_compared() {
        let m = openlens_featuremap::parse(
            "features:\n  - key: pay\n    name: Pay\n    success: paid\n  - key: help\n    name: Help\n",
        )
        .map
        .unwrap();
        let of = |kind: &str, about: &str| metric(Some(&m), kind, about);
        assert_eq!(of("finish", "pay").as_deref(), Some("success:pay"));
        assert_eq!(of("role_use", "admin:pay").as_deref(), Some("success:pay"));
        assert_eq!(of("retention", "help").as_deref(), Some("error_rate"));
        assert_eq!(
            of("unhappy", "feature:help").as_deref(),
            Some("not_great:help")
        );
        assert_eq!(of("unhappy", "error:x").as_deref(), Some("not_great"));
        assert_eq!(of("vital", "LCP").as_deref(), Some("lcp_p75"));
        assert_eq!(of("vital", "TTFB"), None);
        assert_eq!(of("flag_value", "nav").as_deref(), Some("task_completion"));
        assert_eq!(of("route", "GET /a"), None);
    }
}
