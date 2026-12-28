//! Checking an install (the checklist is `openlens_agentkit::verify_report`),
//! the agent rules snippet and day ranges. Moved out of main.rs as is (#307).

use super::*;

/// The wiring checklist an agent must get to all-green before handing over.
pub(super) fn verify<A: Api + ?Sized>(c: &A, project: &str) -> Result<bool, String> {
    let report = verify_report(c, &query_value(project))?;
    let ok = report["ok"] == true;
    out(&report);
    Ok(ok)
}

/// The block an app's own agents add to their `AGENTS.md`: keep the
/// feature map current, and keep releases measured (#524).
pub(super) const RULES_SNIPPET: &str = include_str!("rules.md");

/// Every date from `from` to `to`, inclusive, as YYYY-MM-DD (at most 366).
pub(super) fn days_between(
    from: (i32, u32, u32),
    to: (i32, u32, u32),
) -> Result<Vec<String>, String> {
    fn days_in(y: i32, m: u32) -> u32 {
        match m {
            2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }
    let (mut y, mut m, mut d) = from;
    let mut out = Vec::new();
    loop {
        if d > days_in(y, m) {
            return Err(format!("{y:04}-{m:02}-{d:02} does not exist"));
        }
        out.push(format!("{y:04}-{m:02}-{d:02}"));
        if (y, m, d) >= to {
            break;
        }
        if out.len() >= 366 {
            return Err("export at most 366 days at a time".into());
        }
        d += 1;
        if d > days_in(y, m) {
            d = 1;
            m += 1;
            if m > 12 {
                m = 1;
                y += 1;
            }
        }
    }
    Ok(out)
}
