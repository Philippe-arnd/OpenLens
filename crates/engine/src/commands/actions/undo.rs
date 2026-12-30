//! `actions.undo` (D-382): a person takes back their approval or their
//! dismissal, and the action is as it was before. The journal keeps both
//! lines (D-235): the decision, and that it was undone.

use std::collections::BTreeMap;

use super::*;

/// The last approval or dismissal of an action, and what it replaced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Last {
    /// Its id: an undo names the decision it takes back.
    pub id: String,
    /// What was decided.
    pub choice: Choice,
    /// When (Unix seconds).
    pub at: i64,
    /// [`Tracked::approved`] before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved: Option<String>,
    /// [`Tracked::dismissed`] before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed: Option<Dismissal>,
    /// [`Tracked::asked`] before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<Asked>,
}

impl Last {
    /// The decision `choice` on `t`, which does not hold it yet.
    pub(super) fn of(t: &Tracked, choice: Choice, at: i64) -> Self {
        let now = chrono::Utc::now().to_rfc3339();
        Self {
            id: short_hash(&format!("{}|{}|{now}", t.id, choice.word())),
            choice,
            at,
            approved: t.approved.clone(),
            dismissed: t.dismissed.clone(),
            asked: t.asked.clone(),
        }
    }

    /// The decision that `t` holds from before 0.21: it has no id, and what
    /// it replaced is not known.
    fn unnamed(t: &Tracked) -> Option<Self> {
        let taken = |choice, on: Option<NaiveDate>| Self {
            id: String::new(),
            choice,
            at: on
                .and_then(|d| d.and_hms_opt(0, 0, 0))
                .map_or(0, |d| d.and_utc().timestamp()),
            approved: None,
            dismissed: None,
            asked: None,
        };
        if let Some(d) = &t.dismissed {
            let on = day(&d.until).map(|u| u - chrono::Duration::days(DISMISS_DAYS));
            return Some(taken(Choice::Dismissed, on));
        }
        let on = t.approved.as_ref()?;
        Some(taken(Choice::Approved, day(on)))
    }
}

/// A decision that can be undone, as the page and the API give it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Made {
    /// Its id, for `actions.undo`; empty for one taken before 0.21.
    pub id: String,
    /// What was decided.
    pub decision: Choice,
    /// Day (YYYY-MM-DD, UTC).
    pub day: String,
}

/// The decision on `t` that can be undone now.
pub(super) fn made(t: &Tracked, ticket: Option<&Ticket>, today: NaiveDate) -> Option<Made> {
    let last = t.last.clone().or_else(|| Last::unnamed(t))?;
    refused(&last, t, ticket, today).ok()?;
    Some(Made {
        id: last.id,
        decision: last.choice,
        day: chrono::DateTime::from_timestamp(last.at, 0)
            .map_or_else(String::new, |d| ymd(d.date_naive())),
    })
}

/// The decisions of a project that can be undone now, by action.
///
/// # Errors
/// As [`just_decided`].
pub fn undoable(meta: &Meta, project: &str) -> Result<BTreeMap<String, Made>, Error> {
    let tracked = read(meta, project)?;
    let recorded = tickets::read(meta, project)?;
    let (tickets, now) = (tickets_by_fp(&recorded), today());
    let of = |t: &Tracked| {
        let made = made(t, tickets.get(t.id.as_str()).copied(), now)?;
        Some((t.id.clone(), made))
    };
    Ok(tracked.iter().filter_map(of).collect())
}

/// What a person just did, for the page that follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Just {
    /// The action's id.
    pub id: String,
    /// The question of its proposal, else the title of its finding.
    pub title: String,
    /// The decision; none when they took it back.
    pub made: Option<Made>,
}

/// The decision `decision` on the action `id`, from what is stored: none when
/// it is not the last one, or cannot be undone.
///
/// # Errors
/// [`Error::Storage`] when what is stored cannot be read.
pub fn just_decided(
    meta: &Meta,
    project: &str,
    id: &str,
    decision: &str,
) -> Result<Option<Just>, Error> {
    let tracked = read(meta, project)?;
    let recorded = tickets::read(meta, project)?;
    let ticket = tickets_by_fp(&recorded).get(id).copied();
    Ok(tracked.iter().find(|t| t.id == id).and_then(|t| {
        let made = made(t, ticket, today()).filter(|m| !m.id.is_empty() && m.id == decision)?;
        Some(Just {
            id: t.id.clone(),
            title: asks(t),
            made: Some(made),
        })
    }))
}

/// The action `id`, when the last thing done on it was to take a decision
/// back.
///
/// # Errors
/// As [`just_decided`].
pub fn just_undone(meta: &Meta, project: &str, id: &str) -> Result<Option<Just>, Error> {
    let all = meta
        .decisions(project)
        .map_err(|e| Error::Storage(e.to_string()))?;
    let last = all.iter().find(|d| d.fp == id);
    let Some(d) = last.filter(|d| d.decision == Choice::Undone.word()) else {
        return Ok(None);
    };
    let tracked = read(meta, project)?;
    let title = tracked.iter().find(|t| t.id == id).map(asks);
    Ok(Some(Just {
        id: id.to_owned(),
        title: title.unwrap_or_else(|| d.title.clone()),
        made: None,
    }))
}

/// What `t` asks a person.
fn asks(t: &Tracked) -> String {
    let asked = t.proposed.as_ref().and_then(|p| p.title.as_ref());
    asked.unwrap_or(&t.finding.title).clone()
}

/// Whether nobody did anything on `t`: it says no more than its finding.
pub(super) fn blank(t: &Tracked) -> bool {
    t.proposed.is_none() && t.approved.is_none() && t.dismissed.is_none() && t.asked.is_none()
}

/// Why the decision `last` stands.
fn refused(
    last: &Last,
    t: &Tracked,
    ticket: Option<&Ticket>,
    today: NaiveDate,
) -> Result<(), Error> {
    if last.choice == Choice::Dismissed {
        if hidden(t, today) {
            return Ok(());
        }
        return Err(Error::Invalid(
            "The dismissal is over, so the action is back already.".into(),
        ));
    }
    let Some(k) = ticket else {
        return Ok(());
    };
    // OpenLens opens no issue (D-166), so it cannot close one.
    let issue = k.issue.as_ref().map_or("", |i| i.1.as_str());
    Err(Error::Invalid(format!(
        "An issue is recorded for this action, so its approval cannot be undone. Close the issue where it is: {issue}"
    )))
}

/// Why the last decision on `t` cannot be undone; none when it can, and
/// without one.
pub(super) fn stands(t: &Tracked, ticket: Option<&Ticket>, today: NaiveDate) -> Option<String> {
    let last = t.last.clone().or_else(|| Last::unnamed(t))?;
    refused(&last, t, ticket, today)
        .err()
        .map(|e| e.to_string())
}

/// The decision `said` on `t`, when it is still the last one and can be
/// undone.
fn to_undo(
    t: &Tracked,
    said: &str,
    ticket: Option<&Ticket>,
    today: NaiveDate,
) -> Result<Last, Error> {
    let nothing = || Error::Invalid("There is no decision to undo on this action.".into());
    let last = match &t.last {
        Some(last) => last.clone(),
        None => Last::unnamed(t).ok_or_else(nothing)?,
    };
    if last.id != said.trim() {
        return Err(Error::Invalid(
            "Another decision was taken on this action since, so nothing was undone.".into(),
        ));
    }
    refused(&last, t, ticket, today)?;
    Ok(last)
}

/// The input of `actions.undo`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UndoInput {
    /// Project id.
    pub project: String,
    /// The action's id.
    pub id: String,
    /// The id of the decision to undo ([`Action::last_decision`]); empty for
    /// one taken before 0.21.
    #[serde(default)]
    pub decision: String,
}

/// `actions.undo`: a person takes back the last approval or dismissal of an
/// action, which is as it was before. What they predicted since goes with
/// the approval; the agent's prediction came with its proposal, and stays.
/// Another decision taken since, an approval whose issue is recorded, a
/// dismissal that is over, or nothing to undo, is [`Error::Invalid`].
pub struct Undo;

impl Command for Undo {
    const NAME: &'static str = "actions.undo";
    const ACCESS: Access = Access::Write;
    type Input = UndoInput;
    type Output = Action;

    async fn run<H: Host>(host: &H, _: &Caller, input: UndoInput) -> Result<Action, Error> {
        let p = project(host, &input.project).await?;
        let Everything { all, .. } = everything(host, &p).await?;
        let a = find(all, &input.id)?;
        let recorded = tickets::read(host.meta(), &p.id)?;
        let ticket = tickets_by_fp(&recorded).get(a.id.as_str()).copied();
        let mut undone = None;
        let (was, t) = change(host, &p.id, &a, |t| {
            let last = to_undo(t, &input.decision, ticket, today())?;
            t.approved.clone_from(&last.approved);
            t.dismissed.clone_from(&last.dismissed);
            t.asked.clone_from(&last.asked);
            t.last = None;
            undone = Some(last);
            Ok(())
        })?;
        let mut out = action(
            a.id.clone(),
            a.finding.clone(),
            a.current,
            Some(&t),
            ticket,
            today(),
        );
        let memory = learnings::journal(host, &p, &was, &out, Choice::Undone, "").await;
        let expected = match undone.filter(|l| l.choice == Choice::Approved) {
            Some(l) => predictions::take_back(host.meta(), &p.id, &a.id, l.at),
            None => Ok(()),
        };
        out.unkept = decide::lost([
            (
                "The product memory could not keep that it was undone",
                memory,
            ),
            ("What you expected of it could not be removed", expected),
        ]);
        Ok(out)
    }
}
