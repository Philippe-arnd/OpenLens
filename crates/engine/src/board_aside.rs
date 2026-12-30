//! The blocks of a board that Home does not show and another page does
//! (#1318, D-263): how people feel, the moves between plans, the lifecycle,
//! the visitors, the flag cohorts and the sessions by agents. Three of them
//! read the events of days that are over, so Home does not wait for them.
//! They are read when their page, or a caller of the whole board
//! ([`FullBoard`]), asks for them, apart from the longer [`Detail`].
//!
//! [`Board`] has no field for them, so one that was not read never looks
//! like "nothing there".

use super::*;
use crate::board_blocks::{Block, Blocks, only};
use crate::board_unread::{Unread, all_read};

/// What Home does not show and the page of each block does.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Aside {
    /// Upgrades, downgrades and plan gaps (#712, D-113); none when the
    /// feature map declares no plans, so an app without plans shows
    /// nothing about them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plans: Option<plans::PlanMoves>,
    /// How people feel (#1118, D-178): the mood check's answers over the
    /// window (else the last 7 days) against the window before, counts
    /// only; none when neither showed a prompt or got an answer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood: Option<mood_score::MoodScore>,
    /// Each recent flag's sessions against everyone else.
    pub flag_cohorts: Vec<FlagCohort>,
    /// The lifecycle of the window (#708, D-111), the same numbers as the
    /// `lifecycle` command for these filters; none when the window has no
    /// account created, no anonymous visitor and no active existing user
    /// (#1006).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lifecycle: Option<lifecycle::Lifecycle>,
    /// The anonymous traffic of the window (#709, D-111): entry pages and
    /// channels with their signup rate; none without anonymous sessions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visitors: Option<visitors::Visitors>,
    /// The sessions by agents of the window (#1094, D-233), in no other
    /// number of the board; none without any, or outside production.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_visitors: Option<agent_visitors::AgentVisitors>,
    /// Those that could not be read (D-269); [`Board::unread`] names them
    /// once they are beside their board.
    #[serde(skip)]
    pub unread: Vec<UnreadBlock>,
    /// When the visitors were counted, if that is before the rest (D-266).
    #[serde(skip)]
    pub long_computed_at: Option<chrono::DateTime<Utc>>,
}

impl Aside {
    /// None of them, when `err` kept them all from being read.
    #[must_use]
    pub fn failed(err: &EngineError) -> Self {
        let blocks = [
            BoardBlock::Plans,
            BoardBlock::Mood,
            BoardBlock::FlagCohorts,
            BoardBlock::Lifecycle,
            BoardBlock::Visitors,
            BoardBlock::AgentVisitors,
        ];
        Self {
            unread: blocks.map(|b| UnreadBlock::of(b, err)).to_vec(),
            ..Self::default()
        }
    }

    /// Whether every one was read, for what decides something from them.
    ///
    /// # Errors
    /// [`EngineError::Unread`], which names the missing ones.
    pub fn all_read(&self) -> Result<()> {
        all_read(&self.unread)
    }
}

/// A board and its [`Aside`], for a page that shows one of these blocks.
#[derive(Debug, Clone, Default)]
pub struct WithAside {
    /// What Home shows. It names the blocks of `aside` that were not read.
    pub home: Board,
    /// The others.
    pub aside: Aside,
}

impl WithAside {
    /// `aside` beside its board.
    #[must_use]
    pub fn of(mut home: Board, aside: Aside) -> Self {
        for u in &aside.unread {
            if !home.is_unread(u.block) {
                home.unread.push(u.clone());
            }
        }
        let counted = [home.long_computed_at, aside.long_computed_at];
        home.long_computed_at = counted.into_iter().flatten().min();
        Self { home, aside }
    }
}

/// The [`Aside`] of the board `home`: `home` is the board of the same
/// project, filters and map, and `long` reads the number that takes long. A
/// block that fails is left out and named in [`Aside::unread`] (D-269).
///
/// # Errors
/// What every block starts from cannot be read, or a filter is not
/// acceptable.
pub async fn board_aside(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    home: &Board,
    long: &Long<'_>,
) -> Result<Aside> {
    aside_of(q, project, f, map, home, long, Blocks::Every).await
}

/// [`board_aside`] with some of its `blocks` only: the caller must know which
/// ones it asked for.
pub(crate) async fn aside_of(
    q: &QueryEngine,
    project: &str,
    f: &Filters,
    map: Option<(&FeatureMap, i64)>,
    home: &Board,
    long: &Long<'_>,
    blocks: Blocks<'_>,
) -> Result<Aside> {
    let q = &q.with_params(&f.params()?);
    // The days of the board (D-322).
    let f = &f.on_days_of(q.daily(project).await?);
    let every = blocks.every();
    let (m, version) = (map.map(|(m, _)| m), map.map(|(_, v)| v));
    let (now, window, agents) = home.read.map_or_else(
        || (period::clock(), None, false),
        |r| (r.now, r.window, r.agents),
    );
    let span = window.map_or_else(|| Span::days(30), |(current, _)| current);
    // As far back as the plans read, or the window.
    let back = (span.start / 86_400 + 2).max(90);
    let (anyone, rolled) = futures::join!(
        any_person(q, project),
        board_people::rolled_days_back(q, project, "person_day", version, now, back),
    );
    let (anyone, rolled) = (anyone?, rolled?);
    let src = source(m);
    let tasks = board_sessions::success_features(m, None)?;
    let people = board_people::People {
        src: &src,
        role: m.map_or_else(|| "role".to_owned(), |m| lookups(m).0),
        task: board_sessions::task_of(tasks.as_ref()),
        rolled,
        now,
    };
    let p90 = people.rows(f, 90)?;
    // The same reads as the `lifecycle` command, so both agree (#708).
    let life_reads = lifecycle::Reads {
        src: &src,
        people: &people,
        success_list: tasks.as_ref().map_or("", |(_, event)| event.as_str()),
        churn_days: m.map_or(14, |m| i64::from(m.churn_days())),
        plan_paid: m.and_then(FeatureMap::plan_paying_sql),
    };
    let life = async {
        let by = lifecycle::By::None;
        let read = lifecycle::compute(q, project, f, span, now, &life_reads, by);
        read.await.map(Some)
    };
    let anonymous_traffic = async {
        if anyone {
            let read = visitors::visitors(q, project, f, span, now, &src);
            long.read_window("visitors", read).await
        } else {
            Ok(None)
        }
    };
    // How people feel (#1118, D-178), over the spans of the server line: the
    // board read the last 7 days, for the portfolio.
    let week = board_backend::spans(None);
    let spans = board_backend::spans(window);
    let mood = async {
        if spans == week {
            return Ok(home.mood_7d.clone());
        }
        mood_score::read(q, project, &src, f, spans, now).await
    };
    // In their own environment (#1094), so no other block counts them.
    let by_agents = async {
        if f.environment != openlens_event::DEFAULT_ENVIRONMENT || !agents {
            return Ok::<_, EngineError>(None);
        }
        let v = agent_visitors::sessions(q, project, &src, m, f, span, now).await?;
        Ok((v.sessions > 0).then_some(v))
    };
    let (life, anonymous_traffic, mood, plan_moves, cohorts, by_agents) = futures::join!(
        only(blocks.has(Block::Lifecycle), life),
        only(every, anonymous_traffic),
        only(every, mood),
        // Nothing without `plans:` in the map (#712, #713, D-113).
        only(
            blocks.has(Block::Plans),
            plans::read(q, project, f, m, &p90),
        ),
        only(every, insights::flag_cohorts(q, project, &src, m, f)),
        only(every, by_agents),
    );
    let mut unread = Unread::default();
    let mut aside = Aside {
        lifecycle: unread
            .take(BoardBlock::Lifecycle, life)?
            .flatten()
            .filter(|l| !l.is_empty()),
        visitors: unread
            .take(BoardBlock::Visitors, anonymous_traffic)?
            .flatten(),
        mood: unread.take(BoardBlock::Mood, mood)?.flatten(),
        plans: unread.take(BoardBlock::Plans, plan_moves)?.flatten(),
        flag_cohorts: unread
            .take(BoardBlock::FlagCohorts, cohorts)?
            .unwrap_or_default(),
        agent_visitors: unread.take(BoardBlock::AgentVisitors, by_agents)?.flatten(),
        ..Aside::default()
    };
    aside.unread = unread.blocks();
    aside.long_computed_at = long.oldest();
    Ok(aside)
}
