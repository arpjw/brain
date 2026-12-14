import { execFileSync } from "node:child_process";

export interface BrainClientOptions {
  brainBin?: string;
  dataDir?: string;
  cwd?: string;
  harness?: string;
}

export interface RememberOptions {
  kind?: string;
  title?: string;
  scope?: string;
  importance?: string;
  tags?: string[];
  supersedes?: string;
}

export interface RecallOptions {
  scope?: string;
  limit?: number;
  hybrid?: boolean;
  expandLinks?: boolean;
  files?: string[];
}

export class BrainClient {
  private readonly brainBin: string;
  private readonly dataDir?: string;
  private readonly cwd?: string;
  private readonly harness: string;

  constructor(options: BrainClientOptions = {}) {
    this.brainBin = options.brainBin ?? "brain";
    this.dataDir = options.dataDir;
    this.cwd = options.cwd;
    this.harness = options.harness ?? "ts-sdk";
  }

  private run<T = unknown>(args: string[]): T {
    const fullArgs = ["--json"];
    if (this.dataDir) fullArgs.push("--data-dir", this.dataDir);
    if (this.cwd) fullArgs.push("--cwd", this.cwd);
    fullArgs.push(...args);
    const out = execFileSync(this.brainBin, fullArgs, { encoding: "utf8" }).trim();
    return (out ? JSON.parse(out) : null) as T;
  }

  init() {
    return this.run(["init"]);
  }

  remember(content: string, opts: RememberOptions = {}) {
    const args = [
      "remember",
      content,
      "--kind",
      opts.kind ?? "semantic",
      "--importance",
      opts.importance ?? "normal",
      "--harness",
      this.harness,
    ];
    if (opts.title) args.push("--title", opts.title);
    if (opts.scope) args.push("--scope", opts.scope);
    for (const t of opts.tags ?? []) args.push("--tag", t);
    if (opts.supersedes) args.push("--supersedes", opts.supersedes);
    return this.run(args);
  }

  recall(query: string, opts: RecallOptions = {}) {
    const args = ["recall", query, "--limit", String(opts.limit ?? 10)];
    if (opts.scope) args.push("--scope", opts.scope);
    if (opts.hybrid ?? true) args.push("--hybrid");
    if (opts.expandLinks) args.push("--expand-links");
    for (const f of opts.files ?? []) args.push("--file", f);
    return this.run(args);
  }

  context(opts: { task?: string; query?: string; budget?: number; scope?: string } = {}) {
    const args = ["context", "--budget", String(opts.budget ?? 1500)];
    if (opts.task) args.push("--task", opts.task);
    if (opts.query) args.push("--query", opts.query);
    if (opts.scope) args.push("--scope", opts.scope);
    return this.run(args);
  }

  link(fromId: string, toId: string, relation = "related_to") {
    return this.run(["link", fromId, toId, "--relation", relation]);
  }

  sweep(workingTtlHours = 168) {
    return this.run(["sweep", "--working-ttl-hours", String(workingTtlHours)]);
  }

  doctor(repair = false) {
    return this.run(repair ? ["doctor", "--repair"] : ["doctor"]);
  }
}
