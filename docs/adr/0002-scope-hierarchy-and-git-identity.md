# ADR 0002: Hierarchical Scope Isolation and Git-Aware Project Identity

- **Status:** Accepted
- **Date:** 2026-12-13

## Context

Agents frequently work across multiple repositories, linked Git worktrees, and experimental branches. Relying on raw filesystem paths breaks when directories are moved or when worktrees share a repository; relying on raw remote URLs risks leaking credentials embedded in URLs or failing on local-only repos.

## Decision

1. Represent scopes as a strongly typed hierarchy: `Global`, `Workspace`, `Repository`, `Branch`, `Worktree`, `Task`, `Session`.
2. Derive deterministic `RepositoryId` without modifying the user's Git repository:
   - Prefer the SHA-256 fingerprint of the initial root commit (`git rev-list --max-parents=0 HEAD`) combined with sanitized remote host/path (stripping userinfo/tokens) when available.
   - Fall back to SHA-256 of the canonical common Git directory (`git rev-parse --git-common-dir`), or canonical directory path for non-Git projects.
3. Enforce scope authorization as a hard SQL predicate *before* lexical ranking. Global queries only return Global memories; Repository queries inherit Workspace + Global; Branch/Worktree queries inherit Repository + Workspace + Global.

4. Keep records attached when an identity becomes more complete. When a checkout that was already recorded at the same path runs `git init`, gains its first commit, or gains an `origin` remote, move its records to the new `RepositoryId` in one transaction. Any other change, such as `origin` pointing elsewhere, may be a different project, so it only prints a hint and requires `brain adopt <repo_id>`.
5. Default new memories to `Repository` scope in both the CLI and MCP server, and default checkpoints and handoffs to the active branch. The MCP server re-reads the checked-out branch, commit and remote on each request unless `--scope` fixes its scope.

## Consequences

- **Positive:** Linked worktrees automatically share repository-level decisions while keeping branch/worktree-specific working memory isolated; moved clones with the same Git history retain identity; zero repository mutation.
- **Negative:** Uncommitted empty Git repos without a root commit fall back to canonical path until their first commit, when their records are moved. Moving a directory before that point loses the link.
