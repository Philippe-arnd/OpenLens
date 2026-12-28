//! What a ticket's metric did, as numbers (#1144): the reads a finding on
//! the ticket keeps.

use super::*;

/// The metric of the ticket `fp` when it was drafted and now, as the
/// numbers a finding keeps (#1144); none for a ticket without a metric.
pub(in crate::commands) async fn numbers<H: Host>(
    host: &H,
    p: &Project,
    fp: &str,
    read: &str,
) -> Result<Vec<crate::findings::Number>, Error> {
    let all = load(host.meta(), &p.id);
    let t = all
        .iter()
        .rfind(|t| t.fp == fp)
        .ok_or_else(|| Error::Invalid("No such ticket.".into()))?;
    let Some(metric) = t.metric.as_deref() else {
        return Ok(Vec::new());
    };
    let f = Filters::default();
    let map = host.feature_map(&p.id).await;
    let b = host
        .board(&p.id, &f, map.as_ref().map(|(m, v)| (m, *v)))
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let w = goals::weekly(host.query(), &p.id, map.as_ref().map(|(m, _)| m), &f)
        .await
        .map_err(|e| Error::Unavailable(e.to_string()))?;
    let m = map.as_ref().map(|(m, _)| m);
    let w = crate::commands::subscriptions::with_recurring(host, &p.id, m, &f, w);
    let (label, _, share) = goals::kpi_info(metric);
    let Some(now) = goals::kpi_values_with(&b, &w, metric).0 else {
        return Ok(Vec::new());
    };
    Ok(vec![crate::findings::Number {
        before: t.baseline,
        n: Some(crate::not_great::answers(&w.not_great, metric).unwrap_or(b.sessions.count)),
        n_before: Some(t.baseline_n),
        share,
        ..crate::findings::Number::of(read, label, now)
    }])
}
