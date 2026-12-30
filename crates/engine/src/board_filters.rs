//! What the filter bar of a page offers: the environments, the roles and the
//! latest releases, read without the board (#329).

use super::*;
use crate::population::users_over;

/// Role values read at most: every role a map can declare, and three times
/// as many raw values that match none. A guard, as [`FEATURES`].
const ROLES: usize = 4 * openlens_featuremap::MAX_ROLES;

/// The users of each role of `rows` over `span` (what follows `FROM`, with
/// the UTC `day` of each row), the most first. The raw values that match no
/// role (`unmatched:…`) come after the roles, so no number of them pushes one
/// out. `days` is the same people before the average, to make a share of.
pub(crate) fn roles_sql(rows: &str, span: Span) -> String {
    format!(
        "SELECT role, {users} AS users, {days} AS days, \
         CASE WHEN role LIKE 'unmatched:%' THEN 1 ELSE 0 END AS gap FROM {rows} \
         GROUP BY role ORDER BY gap, users DESC LIMIT {ROLES}",
        users = users_over("day", span),
        days = crate::population::user_days("day", ""),
    )
}

/// What the filter bar of a page needs, without the board (#329): the
/// environments, the roles (with the unmatched ones apart, as on the
/// board) and the latest releases. The pages that read nothing else from
/// the board (Errors, Pages, Events, Audience, Forms…) call this instead of
/// computing the whole board.
///
/// Closed days come from `person_day`, whatever the map they were rolled
/// with: it keeps the release and the role as the app sent them, and the map
/// in force names the role here (D-267).
pub async fn filter_options(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<&FeatureMap>,
) -> Result<Board> {
    let q = &q.with_params(&f.params()?);
    let now = chrono::Utc::now();
    let (src, role) = (source(map), board_detail::role_of(map));
    let rolled = crate::releases::rolled_days(q, project, now).await?;
    let any_role = Filters {
        role: None,
        ..f.clone()
    };
    let (skip, from_rollup) =
        board_people::split_span(&rolled, now, Span::days(30), &any_role, &role);
    let mut people = format!(
        "SELECT distinct_id, role, date AS day FROM {src} WHERE {w}{skip}",
        w = any_role.clause_at(30, now)?
    );
    if let Some(w) = from_rollup {
        people.push_str(&format!(
            " UNION ALL SELECT person AS distinct_id, {role} AS role, date AS day \
             FROM person_day WHERE {w}"
        ));
    }
    let roles_sql = roles_sql(&format!("({people}) AS people"), Span::days(30));
    let (roles, releases, stored) = futures::join!(
        q.sql(project, &roles_sql),
        newest_releases(q, project, f, &src, &role, &rolled, board_window::NEWEST),
        q.raw_summary(project),
    );
    let mut b = Board {
        filters: Some(f.clone()),
        ..Board::default()
    };
    b.set_roles(&roles?.rows);
    b.newest_releases = releases?;
    b.environments = stored?.environments;
    Ok(b)
}

/// Releases [`releases_seen`] reads at most: far more than a team ships in
/// 90 days, and under the rows one query may return.
const MAX_SEEN: usize = 5_000;

/// Every release production was seen with over 90 days, newest first, by
/// its first event in UTC: what the filter bar reads, without its limit to
/// the newest few (D-278).
pub(crate) async fn releases_seen(q: &QueryEngine, project: &str) -> Result<Vec<ReleaseMarker>> {
    let f = Filters::default();
    let q = &q.with_params(&f.params()?);
    let rolled = crate::releases::rolled_days(q, project, chrono::Utc::now()).await?;
    let (src, role) = (source(None), board_detail::role_of(None));
    newest_releases(q, project, &f, &src, &role, &rolled, MAX_SEEN).await
}

/// The `limit` newest releases seen over 90 days, whatever the release
/// filter: the `rolled` closed days come from `person_day` (#748), the rest
/// from the events. `role` maps the rollup's raw role to the canonical one.
pub(crate) async fn newest_releases(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    src: &str,
    role: &str,
    rolled: &[chrono::NaiveDate],
    limit: usize,
) -> Result<Vec<ReleaseMarker>> {
    let any_release = Filters {
        release: None,
        ..f.clone()
    };
    let now = chrono::Utc::now();
    let (skip, from_rollup) =
        board_people::split_span(rolled, now, Span::days(90), &any_release, role);
    let w = any_release.clause_at(90, now)?;
    let mut seen = format!(
        "SELECT release, min(timestamp) AS first FROM {src} \
         WHERE {w}{skip} AND release IS NOT NULL GROUP BY release"
    );
    if let Some(r) = from_rollup {
        seen.push_str(&format!(
            " UNION ALL SELECT release, min(first_ts) AS first FROM person_day \
             WHERE {r} AND release IS NOT NULL GROUP BY release"
        ));
    }
    let sql = format!(
        "SELECT release, date_part('epoch', min(first)) AS secs FROM ({seen}) AS r \
         GROUP BY release ORDER BY min(first) DESC LIMIT {limit}"
    );
    Ok(q.sql(project, &sql)
        .await?
        .rows
        .iter()
        .filter_map(|r| {
            Some(ReleaseMarker {
                release: text(r, "release")?,
                first_seen: crate::releases::local(float(r, "secs"), &f.tz),
            })
        })
        .collect())
}
