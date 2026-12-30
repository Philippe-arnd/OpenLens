//! What is behind an answer, in the exported conversation (#1437).

use openlens_ui::{AskChart, AskFact};

use super::Turn;

/// What the numbers do not prove, the facts, and the days of the curve; the
/// evidence of a turn without facts.
pub(super) fn behind(md: &mut String, t: &Turn) {
    if let Some(limit) = &t.limit {
        md.push_str(&format!("\n{limit}\n"));
    }
    if t.facts.is_empty() {
        for (l, e) in &t.evidence {
            md.push_str(&format!("\n- {l}: `{e}`"));
        }
    } else {
        md.push_str("\nWhere it comes from:\n");
        for f in &t.facts {
            fact(md, f);
        }
    }
    if let Some(c) = &t.chart {
        curve(md, c);
    }
}

fn fact(md: &mut String, f: &AskFact) {
    let value = f
        .value
        .as_ref()
        .map_or_else(String::new, |v| format!("**{v}** "));
    md.push_str(&format!("\n- {value}{} ({})", f.text, f.origin()));
    // A query can hold lines: they stay in its item.
    let at = f.query.as_ref().or(f.link.as_ref());
    if let Some(at) = at {
        let line = at.split_whitespace().collect::<Vec<_>>().join(" ");
        md.push_str(&format!(": `{line}`"));
    }
}

fn curve(md: &mut String, c: &AskChart) {
    let said = |v: Option<&Option<f64>>| {
        v.copied()
            .flatten()
            .map_or_else(|| "-".to_owned(), |v| c.shown(v))
    };
    let compared = !c.before.is_empty();
    md.push_str(&format!("\n\n{}:\n\n| Day | Value |", c.title));
    if compared {
        md.push_str(&format!(" {} days before |", c.now.len()));
    }
    md.push_str(if compared {
        "\n|---|---|---|"
    } else {
        "\n|---|---|"
    });
    for (i, v) in c.now.iter().enumerate() {
        let out: Vec<&str> = c
            .releases
            .iter()
            .filter(|(at, _)| *at == i)
            .map(|(_, name)| name.as_str())
            .collect();
        let release = if out.is_empty() {
            String::new()
        } else {
            format!(" ({})", out.join(", "))
        };
        let day = c.day(i).unwrap_or_default();
        md.push_str(&format!("\n| {day}{release} | {} |", said(Some(v))));
        if compared {
            md.push_str(&format!(" {} |", said(c.before.get(i))));
        }
    }
    md.push('\n');
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_export_has_the_facts_the_limit_and_the_days_of_the_curve() {
        let turn: Turn = serde_json::from_value(serde_json::json!({
            "at": "2026-11-01T10:00:00+00:00", "question": "Why?", "answer": "A.",
            "evidence": [["Trend", "/p/d"]],
            "limit": "One week only.",
            "facts": [
                { "id": "f1", "value": "31%", "text": "of people used Export",
                  "source": "Features", "period": "last 30 days", "link": "/p/d/features/export" },
                { "id": "f2", "text": "3 rows", "source": "SQL", "query": "SELECT 1,\n  2" },
            ],
            "chart": { "title": "People", "from": "2026-10-30", "now": [4.0, null, 6.0],
                "before_from": "2026-10-27", "before": [1.0, 2.0, 3.0],
                "releases": [[2, "v2"]] },
        }))
        .unwrap();
        let mut md = String::new();
        behind(&mut md, &turn);
        for line in [
            "One week only.",
            "- **31%** of people used Export (Features, last 30 days): `/p/d/features/export`",
            "- 3 rows (SQL): `SELECT 1, 2`",
            "| Day | Value | 3 days before |",
            "| 2026-10-31 | - | 2 |",
            "| 2026-11-01 (v2) | 6 | 3 |",
        ] {
            assert!(md.lines().any(|l| l == line), "{line}: {md}");
        }
        assert!(!md.contains("- Trend"), "the facts say it: {md}");

        let old = Turn {
            facts: Vec::new(),
            limit: None,
            chart: None,
            ..turn
        };
        let mut md = String::new();
        behind(&mut md, &old);
        assert_eq!(md, "\n- Trend: `/p/d`");
    }
}
