//! The checks of the user's open pull requests and of the default branch of their own repositories, as GitHub's
//! GraphQL API reports them.

use serde_json::Value;

/// The GraphQL query [`parse`] reads the answer of.
pub const QUERY: &str = "query{viewer{pullRequests(first:20,states:OPEN,orderBy:{field:UPDATED_AT,direction:DESC}){nodes{number title url repository{nameWithOwner} commits(last:1){nodes{commit{oid statusCheckRollup{state}}}}}} repositories(first:10,affiliations:[OWNER],orderBy:{field:PUSHED_AT,direction:DESC}){nodes{nameWithOwner url defaultBranchRef{name target{... on Commit{oid statusCheckRollup{state}}}}}}}}";

/// Where the checks of one commit stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiState {
    /// Still pending or expected.
    Running,
    /// All checks succeeded.
    Passed,
    /// A check failed or errored.
    Failed,
}

/// The checks of the newest commit of a pull request or of a default branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiRun {
    /// The pull request or repository address and the commit: the identity of one run.
    pub key: String,
    /// `owner/name`.
    pub repo: String,
    /// `#47 title` or the branch name.
    pub label: String,
    /// The page that lists the checks.
    pub url: String,
    /// Where the checks stand.
    pub state: CiState,
}

/// The state of `commit`'s checks; `None` for a commit without checks.
fn state_of(commit: &Value) -> Option<CiState> {
    match commit.pointer("/statusCheckRollup/state")?.as_str()? {
        "PENDING" | "EXPECTED" => Some(CiState::Running),
        "SUCCESS" => Some(CiState::Passed),
        "FAILURE" | "ERROR" => Some(CiState::Failed),
        _ => None,
    }
}

fn text<'a>(node: &'a Value, pointer: &str) -> Option<&'a str> {
    node.pointer(pointer)?.as_str()
}

fn pull_run(pull: &Value) -> Option<CiRun> {
    let commit = pull.pointer("/commits/nodes/0/commit")?;
    let state = state_of(commit)?;
    let url = text(pull, "/url")?;
    Some(CiRun {
        key: format!("{url}{}", text(commit, "/oid")?),
        repo: text(pull, "/repository/nameWithOwner")?.to_owned(),
        label: format!(
            "#{} {}",
            pull.get("number")?.as_u64()?,
            text(pull, "/title")?
        ),
        url: format!("{url}/checks"),
        state,
    })
}

fn branch_run(repo: &Value) -> Option<CiRun> {
    let commit = repo.pointer("/defaultBranchRef/target")?;
    let state = state_of(commit)?;
    let url = text(repo, "/url")?;
    Some(CiRun {
        key: format!("{url}{}", text(commit, "/oid")?),
        repo: text(repo, "/nameWithOwner")?.to_owned(),
        label: text(repo, "/defaultBranchRef/name")?.to_owned(),
        url: format!("{url}/actions"),
        state,
    })
}

/// The runs in the answer to [`QUERY`]; commits without checks are left out. `None` when `json` is not that answer.
#[must_use]
pub fn parse(json: &str) -> Option<Vec<CiRun>> {
    let root: Value = serde_json::from_str(json).ok()?;
    let pulls = root
        .pointer("/data/viewer/pullRequests/nodes")?
        .as_array()?;
    let repos = root
        .pointer("/data/viewer/repositories/nodes")?
        .as_array()?;
    Some(
        pulls
            .iter()
            .filter_map(pull_run)
            .chain(repos.iter().filter_map(branch_run))
            .collect(),
    )
}

/// The runs of `after` that were running in `before` and have now ended.
#[must_use]
pub fn finished(before: &[CiRun], after: &[CiRun]) -> Vec<CiRun> {
    after
        .iter()
        .filter(|run| run.state != CiState::Running)
        .filter(|run| {
            before
                .iter()
                .any(|old| old.key == run.key && old.state == CiState::Running)
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(pull_state: &str) -> String {
        format!(
            r#"{{"data":{{"viewer":{{"pullRequests":{{"nodes":[{{"number":47,"title":"Idle","url":"https://github.com/a/b/pull/47","repository":{{"nameWithOwner":"a/b"}},"commits":{{"nodes":[{{"commit":{{"oid":"c1","statusCheckRollup":{pull_state}}}}}]}}}}]}},"repositories":{{"nodes":[{{"nameWithOwner":"a/b","url":"https://github.com/a/b","defaultBranchRef":{{"name":"master","target":{{"oid":"c2","statusCheckRollup":{{"state":"FAILURE"}}}}}}}},{{"nameWithOwner":"a/empty","url":"https://github.com/a/empty","defaultBranchRef":null}}]}}}}}}}}"#
        )
    }

    #[test]
    fn a_running_pull_request_and_a_failed_branch_are_read() {
        let runs = parse(&answer(r#"{"state":"PENDING"}"#)).unwrap();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].label, "#47 Idle");
        assert_eq!(runs[0].url, "https://github.com/a/b/pull/47/checks");
        assert_eq!(runs[0].state, CiState::Running);
        assert_eq!(runs[1].label, "master");
        assert_eq!(runs[1].url, "https://github.com/a/b/actions");
        assert_eq!(runs[1].state, CiState::Failed);
    }

    #[test]
    fn a_commit_without_checks_is_left_out_and_junk_is_refused() {
        assert_eq!(parse(&answer("null")).unwrap().len(), 1);
        assert_eq!(parse("not json"), None);
        assert_eq!(parse(r#"{"errors":[]}"#), None);
    }

    #[test]
    fn only_a_run_seen_running_is_reported_once() {
        let running = parse(&answer(r#"{"state":"PENDING"}"#)).unwrap();
        let failed = parse(&answer(r#"{"state":"FAILURE"}"#)).unwrap();
        let done = finished(&running, &failed);
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].label, "#47 Idle");
        assert!(finished(&failed, &failed).is_empty());
        assert!(finished(&[], &failed).is_empty());
    }
}
