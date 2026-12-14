"""Thin zero-dependency Python client for the `brain` CLI/MCP runtime."""

from __future__ import annotations

import json
import subprocess
from pathlib import Path
from typing import Any, Dict, List, Optional


class BrainError(RuntimeError):
    """Raised when the underlying `brain` CLI exits with an error."""


class BrainClient:
    """Subprocess-backed Python client for local `brain` persistent memory."""

    def __init__(
        self,
        brain_bin: str = "brain",
        data_dir: Optional[str | Path] = None,
        cwd: Optional[str | Path] = None,
        harness: str = "python-sdk",
    ) -> None:
        self.brain_bin = brain_bin
        self.data_dir = str(data_dir) if data_dir is not None else None
        self.cwd = str(cwd) if cwd is not None else None
        self.harness = harness

    def _run(self, args: List[str]) -> Any:
        cmd = [self.brain_bin, "--json"]
        if self.data_dir:
            cmd.extend(["--data-dir", self.data_dir])
        if self.cwd:
            cmd.extend(["--cwd", self.cwd])
        cmd.extend(args)
        proc = subprocess.run(cmd, capture_output=True, text=True, check=False)
        if proc.returncode != 0:
            raise BrainError(proc.stderr.strip() or f"brain exited with {proc.returncode}")
        out = proc.stdout.strip()
        return json.loads(out) if out else None

    def init(self) -> Dict[str, Any]:
        return self._run(["init"])

    def status(self, scope: Optional[str] = None, all_scopes: bool = False) -> Dict[str, Any]:
        args = ["status"]
        if scope:
            args.extend(["--scope", scope])
        if all_scopes:
            args.append("--all")
        return self._run(args)

    def remember(
        self,
        content: str,
        *,
        kind: str = "semantic",
        title: Optional[str] = None,
        scope: Optional[str] = None,
        importance: str = "normal",
        tags: Optional[List[str]] = None,
        supersedes: Optional[str] = None,
    ) -> Dict[str, Any]:
        args = ["remember", content, "--kind", kind, "--importance", importance, "--harness", self.harness]
        if title:
            args.extend(["--title", title])
        if scope:
            args.extend(["--scope", scope])
        for tag in tags or []:
            args.extend(["--tag", tag])
        if supersedes:
            args.extend(["--supersedes", supersedes])
        return self._run(args)

    def recall(
        self,
        query: str,
        *,
        scope: Optional[str] = None,
        limit: int = 10,
        hybrid: bool = True,
        expand_links: bool = False,
        files: Optional[List[str]] = None,
    ) -> Dict[str, Any]:
        args = ["recall", query, "--limit", str(limit)]
        if scope:
            args.extend(["--scope", scope])
        if hybrid:
            args.append("--hybrid")
        if expand_links:
            args.append("--expand-links")
        for f in files or []:
            args.extend(["--file", f])
        return self._run(args)

    def context(
        self,
        *,
        task: Optional[str] = None,
        query: Optional[str] = None,
        budget: int = 1500,
        scope: Optional[str] = None,
    ) -> Dict[str, Any]:
        args = ["context", "--budget", str(budget)]
        if task:
            args.extend(["--task", task])
        if query:
            args.extend(["--query", query])
        if scope:
            args.extend(["--scope", scope])
        return self._run(args)

    def checkpoint(
        self,
        objective: str,
        *,
        completed: Optional[List[str]] = None,
        remaining: Optional[List[str]] = None,
        next_action: Optional[str] = None,
    ) -> Dict[str, Any]:
        args = ["checkpoint", "--objective", objective, "--harness", self.harness]
        for item in completed or []:
            args.extend(["--completed", item])
        for item in remaining or []:
            args.extend(["--remaining", item])
        if next_action:
            args.extend(["--next-action", next_action])
        return self._run(args)

    def link(self, from_id: str, to_id: str, relation: str = "related_to") -> Dict[str, Any]:
        return self._run(["link", from_id, to_id, "--relation", relation])

    def sweep(self, working_ttl_hours: int = 168) -> Dict[str, Any]:
        return self._run(["sweep", "--working-ttl-hours", str(working_ttl_hours)])

    def doctor(self, repair: bool = False) -> Dict[str, Any]:
        args = ["doctor"]
        if repair:
            args.append("--repair")
        return self._run(args)
