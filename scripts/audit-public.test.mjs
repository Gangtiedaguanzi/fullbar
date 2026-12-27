import { it, expect } from "vitest";
import { mkdtempSync, writeFileSync, unlinkSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { execFileSync, spawnSync } from "node:child_process";

it("publication audit catches removed historical credentials without printing their value", () => {
  const cwd = mkdtempSync(join(tmpdir(), "cockpit-audit-test-"));
  const git = args => execFileSync("git", args, { cwd, stdio: "pipe" });
  const commit = message => git(["-c", "user.name=Test", "-c", "user.email=test@users.noreply.github.com", "-c", "commit.gpgsign=false", "commit", "-m", message]);
  const audit = args => spawnSync(process.execPath, [fileURLToPath(new URL("./audit-public.mjs", import.meta.url)), ...args], { cwd, encoding: "utf8" });
  const synthetic = "ghp_" + "a".repeat(30);
  try {
    git(["init"]);
    writeFileSync(join(cwd, "notes.txt"), `credential=${synthetic}\n`);
    git(["add", "notes.txt"]); commit("synthetic fixture");
    const current = audit([]);
    expect(current.status).toBe(1);
    expect(current.stderr).toContain("access token");
    expect(current.stderr).not.toContain(synthetic);
    unlinkSync(join(cwd, "notes.txt"));
    writeFileSync(join(cwd, "README.md"), "Synthetic fixture only.\n");
    git(["add", "-A"]); commit("remove fixture");
    expect(audit([]).status).toBe(0);
    const history = audit(["--history"]);
    expect(history.status).toBe(1);
    expect(history.stderr).toContain("notes.txt@");
    expect(history.stderr).not.toContain(synthetic);
  } finally { rmSync(cwd, { recursive: true, force: true }); }
});

it("publication audit catches keys, personal paths, emails, local terms and non-noreply authors", () => {
  const cwd = mkdtempSync(join(tmpdir(), "cockpit-audit-test-"));
  const git = args => execFileSync("git", args, { cwd, stdio: "pipe" });
  const audit = args => spawnSync(process.execPath, [fileURLToPath(new URL("./audit-public.mjs", import.meta.url)), ...args], { cwd, encoding: "utf8" });
  const commitAs = (email, message) => git(["-c", "user.name=Test", "-c", `user.email=${email}`, "-c", "commit.gpgsign=false", "commit", "-m", message]);
  const lines = {
    "API key": "key = sk-" + "0123456789abcdef".repeat(2),
    "updater signing key": Buffer.from("untrusted comment: rsign encrypted " + "secret key").toString("base64"),
    // Fixtures are split so this file passes the audit itself
    "personal home path": "log in C:" + "\\Users\\alice\\AppData",
    "local drive path": "project at E:" + "\\Work\\thing",
    "email address": "contact someone" + "@mail.example.cn",
    "private term (local denylist)": "signed, Zyxwvut Qponm",
  };
  // Things that must stay allowed
  const fine = "C:\\Users\\<you>\\x  /Users/runner/x  icon@2x.png  dev@fullbar.invalid  a@users.noreply.github.com  %APPDATA%\\app";
  try {
    git(["init"]);
    writeFileSync(join(cwd, ".git", "info", "audit-denylist"), "# private\nzyxwvut qponm\n");
    writeFileSync(join(cwd, "fine.txt"), fine + "\n");
    git(["add", "fine.txt"]); commitAs("test@users.noreply.github.com", "clean");
    expect(audit([]).status).toBe(0);
    expect(audit(["--rev", "HEAD", "--authors", "HEAD"]).status).toBe(0);
    writeFileSync(join(cwd, "bad.txt"), Object.values(lines).join("\n") + "\n");
    git(["add", "bad.txt"]); commitAs("someone" + "@mail.example.cn", "leaky");
    const r = audit(["--rev", "HEAD", "--authors", "HEAD", "-1"]);
    expect(r.status).toBe(1);
    for (const kind of Object.keys(lines)) expect(r.stderr).toContain(kind);
    expect(r.stderr).toContain("author email is not a GitHub noreply address");
    expect(r.stderr).not.toContain("zyxwvut");
    expect(r.stderr).not.toContain("fine.txt");
  } finally { rmSync(cwd, { recursive: true, force: true }); }
});
