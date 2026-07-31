//! Git graph error types
//!
//! Mirrors mermaid.js gitGraphAst.ts error semantics so users porting
//! diagrams get the same descriptive failures instead of silent no-ops.

use thiserror::Error;

/// Errors raised while interpreting git graph statements
#[derive(Debug, Error, PartialEq, Eq)]
pub enum GitGraphError {
    /// `branch x` where branch `x` already exists
    #[error("Trying to create an existing branch. (Help: Either use a new name if you want create a new branch or try using \"checkout {0}\")")]
    DuplicateBranch(String),

    /// `checkout x` / `switch x` where branch `x` was never created
    #[error("Trying to checkout branch which is not yet created. (Help try using \"branch {0}\")")]
    CheckoutUnknownBranch(String),

    /// A statement that requires a branch name did not provide one
    #[error("Expected a branch name after \"{0}\"")]
    MissingBranchName(&'static str),

    /// `merge x` while `x` is the current branch
    #[error("Incorrect usage of \"merge\". Cannot merge a branch to itself")]
    MergeSelf,

    /// `merge x` while the current branch has no commits
    #[error("Incorrect usage of \"merge\". Current branch ({0}) has no commits")]
    MergeCurrentNoCommits(String),

    /// `merge x` where branch `x` does not exist
    #[error("Incorrect usage of \"merge\". Branch to be merged ({0}) does not exist")]
    MergeUnknownBranch(String),

    /// `merge x` where branch `x` has no commits
    #[error("Incorrect usage of \"merge\". Branch to be merged ({0}) has no commits")]
    MergeBranchNoCommits(String),

    /// `merge x` where both branches point at the same commit
    #[error("Incorrect usage of \"merge\". Both branches have same head")]
    MergeSameHead,

    /// `merge x id: "y"` where commit `y` already exists
    #[error(
        "Incorrect usage of \"merge\". Commit with id:{0} already exists, use different custom id"
    )]
    MergeDuplicateCommitId(String),

    /// `cherry-pick` without an id, or with an id of a commit that does not exist
    #[error("Incorrect usage of \"cherry-pick\". Source commit id should exist and provided")]
    CherryPickSourceMissing,

    /// `cherry-pick` with a parent that is not an immediate parent of the source
    #[error("Invalid operation: The specified parent commit is not an immediate parent of the cherry-picked commit.")]
    CherryPickInvalidParent,

    /// `cherry-pick` of a merge commit without a parent attribute
    #[error("Incorrect usage of cherry-pick: If the source commit is a merge commit, an immediate parent commit must be specified.")]
    CherryPickMergeNeedsParent,

    /// `cherry-pick` of a commit that is already on the current branch
    #[error("Incorrect usage of \"cherry-pick\". Source commit is already on current branch")]
    CherryPickSameBranch,

    /// `cherry-pick` while the current branch has no commits
    #[error("Incorrect usage of \"cherry-pick\". Current branch ({0}) has no commits")]
    CherryPickCurrentNoCommits(String),
}
