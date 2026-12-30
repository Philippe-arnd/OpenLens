//! Where every query reads its events from, and the rules it counts them by.

use super::*;

/// The event source: the raw `events` table, or, with a feature map, a
/// projection where `role` is the canonical role and `feature` includes
/// route-matched features. Every query reads from this, so the map applies
/// everywhere without rewriting stored data.
pub fn source(map: Option<&FeatureMap>) -> String {
    source_from(map, "events")
}

/// [`source`] over `from` (a table or CTE with the columns of `events`)
/// instead of `events`: a query resolves the map only on the rows it
/// kept (D-072).
pub(crate) fn source_from(map: Option<&FeatureMap>, from: &str) -> String {
    match map {
        None if from == "events" => "events".into(),
        None => format!("(SELECT * FROM {from}) AS events"),
        Some(m) => {
            let (role, feature) = lookups(m);
            format!(
                "(SELECT uuid, event, distinct_id, session_id, timestamp, received_at, url, path, \
                 account, plan, environment, release, flags, properties, date, {VITAL_COLUMNS}, {FACT_COLUMNS}, \
                 {role} AS role, {feature} AS feature, feature AS {OWN_FEATURE} FROM {from}) AS events"
            )
        }
    }
}

/// The column of a projection [`source`] makes with a map that keeps the
/// feature an event named itself (`$feature`, from a `data-feature`
/// ancestor of a click), before the map's routes and success events
/// claim it (#988, D-158). A click whose `feature` is set but whose own
/// feature is not fell back to its page's feature.
const OWN_FEATURE: &str = "own_feature";

/// The column of `src` (a [`source`]) holding an event's own feature:
/// [`OWN_FEATURE`] in a map's projection, else `feature` itself (no map
/// resolves anything there).
#[must_use]
pub(crate) fn own_feature(src: &str) -> &'static str {
    if src.contains(&format!(" AS {OWN_FEATURE} ")) {
        OWN_FEATURE
    } else {
        "feature"
    }
}

/// The role and feature expressions of `map` (#446): calls to functions
/// that apply its rules in Rust, defined once per set of rules, or the
/// reference `CASE` expressions when the rules cannot be applied in Rust
/// with the same result.
pub(crate) fn lookups(m: &FeatureMap) -> (String, String) {
    use std::hash::{Hash, Hasher};
    let (role_sql, feature_sql) = (m.role_sql(), m.feature_sql());
    // The SQL is the rules, written out: same SQL, same functions.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (&role_sql, &feature_sql).hash(&mut h);
    let id = h.finish();
    let (role_fn, feature_fn) = (
        format!("role_of_{id:016x}"),
        format!("feature_of_{id:016x}"),
    );
    let defined = openlens_query::functions::is_defined(&role_fn)
        && openlens_query::functions::is_defined(&feature_fn);
    if !defined {
        let Some(r) = openlens_featuremap::Resolver::new(m) else {
            return (role_sql, feature_sql);
        };
        let r = std::sync::Arc::new(r);
        let rr = r.clone();
        openlens_query::functions::define(
            &role_fn,
            1,
            std::sync::Arc::new(move |a: &[Option<&str>], out: &mut String| {
                match rr.role(a.first().copied().flatten()) {
                    Some(v) => {
                        out.push_str(&v);
                        true
                    }
                    None => false,
                }
            }),
        );
        openlens_query::functions::define(
            &feature_fn,
            3,
            std::sync::Arc::new(move |a: &[Option<&str>], out: &mut String| {
                let arg = |i: usize| a.get(i).copied().flatten();
                match r.feature(arg(0), arg(1), arg(2)) {
                    Some(v) => {
                        out.push_str(v);
                        true
                    }
                    None => false,
                }
            }),
        );
    }
    (
        format!("{role_fn}(role)"),
        format!("{feature_fn}(event, path, feature)"),
    )
}

/// Whether `distinct_id` is a user (#1163, D-150, D-191): the one rule of
/// every number called "users". A user is an identified person (`persons`);
/// a project that never identified anyone outside its team counts every
/// visitor. The `$server` pseudo user of server events (#593 D) is never a
/// user. Somebody signed in and anonymous is one, for a day: a number over
/// several days, or that follows people, is in [`population`] (D-322). The team is left out by the filters' clause, unless it is asked
/// for ([`Filters::internal`]).
///
/// `is_user` is a function of the query layer, which holds the rule, so it
/// also works inside an aggregate (see [`USERS`]). It is a lookup, not
/// `IN (SELECT person FROM persons)`: with a fallback that form was 20×
/// slower, or returned rows out of order (#159).
pub(crate) const USER: &str = "is_user(distinct_id)";

/// How many users the rows hold, beside events, sessions or visitors that
/// are counted on all traffic (#1163, D-191).
pub(crate) const USERS: &str =
    "count(DISTINCT CASE WHEN is_user(distinct_id) THEN distinct_id END)";

/// Not the `$server` pseudo user (`openlens_event::names::SERVER_ID`,
/// #593 D): server events tied to no user are no visitor either.
pub(crate) const NOT_SERVER: &str = "distinct_id <> '$server'";

/// Whether the project said that anyone outside its team signed in, in
/// detail (the `persons` table is cached) or anonymously: `openlens-cli
/// verify` identifies a test person marked internal, which must not end the
/// fallback of [`USER`] (#1163). Only for what depends on the answer itself;
/// to count users, use [`USER`], and a page says which rule it follows.
///
/// # Errors
/// The people cannot be read.
pub async fn any_person(q: &QueryEngine, project: &str) -> Result<bool> {
    if q.daily(project).await?.on() {
        return Ok(true);
    }
    let rows = q
        .sql(
            project,
            "SELECT count(*) AS n FROM persons WHERE NOT internal",
        )
        .await?
        .rows;
    Ok(rows.first().map_or(0, |r| int(r, "n")) > 0)
}

/// Events a person does on purpose: the rule `session_day` is rolled up
/// with, so the board's sessions read from the events and from the rollup
/// agree on bounces (D-041, D-047).
pub(crate) use openlens_query::INTERACTION;

/// The errors an event counts for, repeats included (#703, D-107), the
/// occurrences one `$error` row stands for, and the weight of a sampled
/// distribution-only event (#702, D-107).
pub(crate) use openlens_query::{ERROR_COUNT, OCCURRENCES, SAMPLE_WEIGHT};

/// The typed columns of a `$vital` (#449), written at ingestion.
const VITAL_COLUMNS: &str = "vital_name, vital_value, vital_device, vital_el, vital_kind, \
     vital_res, vital_ttfb, vital_load_delay, vital_load_time, vital_render_delay, \
     vital_input_delay, vital_processing, vital_presentation";

/// The typed error, acquisition and friction facts (#482), and TTFB's
/// parts, the network and interrupted requests (#971), written at ingestion.
const FACT_COLUMNS: &str = "vital_rating, error_message, error_source, error_stack, acq_channel, \
     acq_utm_source, acq_utm_campaign, acq_ref_host, click_rage, facts_version, ttfb_wait, \
     ttfb_dns, ttfb_connect, ttfb_tls, ttfb_server, net_rtt, net_type, request_interrupted";
