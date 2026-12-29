//! Checking an install (the checklist is `openlens_agentkit::verify_report`)
//! and the agent rules snippet. Moved out of main.rs as is (#307).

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
