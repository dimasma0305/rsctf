use crate::utils::error::{AppError, AppResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DesiredStateDecision {
    AlreadyCurrent,
    Transition { next_revision: i64 },
}

pub(crate) fn decide_desired_state<T: PartialEq>(
    current: T,
    current_revision: i64,
    desired: T,
    expected_revision: i64,
    resource: &str,
) -> AppResult<DesiredStateDecision> {
    // A command observed at the current revision is an ordinary no-op when its
    // desired value is already authoritative. A command observed at exactly
    // the preceding revision is the one safe lost-response replay: one real
    // transition necessarily produced the current value and revision.
    //
    // Do not accept older matching values. After two or more transitions the
    // same value can recur, but that does not make the old command a replay
    // of the latest transition.
    let exact_replay =
        desired == current && expected_revision.checked_add(1) == Some(current_revision);
    if desired == current && (expected_revision == current_revision || exact_replay) {
        return Ok(DesiredStateDecision::AlreadyCurrent);
    }
    if expected_revision != current_revision {
        return Err(AppError::conflict(format!(
            "{resource} state changed; current revision is {current_revision}"
        )));
    }
    let next_revision = current_revision
        .checked_add(1)
        .filter(|revision| *revision <= 9_007_199_254_740_991)
        .ok_or_else(|| AppError::conflict(format!("{resource} control revision is exhausted")))?;
    Ok(DesiredStateDecision::Transition { next_revision })
}
