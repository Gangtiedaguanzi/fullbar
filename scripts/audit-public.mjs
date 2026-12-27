import { execFileSync } from 'node:child_process';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';

// Defense-in-depth, not a guarantee. Review binary assets separately.
// Source ZIPs have no Git metadata but must pass the same current-source privacy scan.
//
//   node scripts/audit-public.mjs                  scan the working tree (tracked + untracked, not ignored)
//   node scripts/audit-public.mjs --history        also scan every blob in every commit
//   node scripts/audit-public.mjs --rev <commit>   scan that commit's files instead of the working tree
//   node scripts/audit-public.mjs --authors <revs> check author/committer emails and messages of those commits
//                                                   (anything git log accepts, e.g. abc123..def456 or HEAD -1; put it last)
//
// Private terms that must never be published (a real name, an email, a username) go in
// <git common dir>/info/audit-denylist, one per line. That file never leaves this machine
// and its contents are never printed.
const args = process.argv.slice(2);
const optValue = name => { const i = args.indexOf(name); return i >= 0 ? args[i + 1] : null; };
const rev = optValue('--rev');
const authorsAt = args.indexOf('--authors');
// --authors takes the rest of the command line as git log arguments, so it goes last
const authorRevs = authorsAt >= 0 ? args.slice(authorsAt + 1) : null;
if (authorRevs && !authorRevs.length) throw new Error('--authors needs a revision range, e.g. --authors HEAD -1');

function sourceFiles(root = '.') {
  return readdirSync(root, { withFileTypes: true }).flatMap(entry => {
    if (['.git', 'node_modules', 'target', 'dist', 'coverage', 'artifacts', '.wrangler', '.DS_Store'].includes(entry.name)) return [];
    const path = root === '.' ? entry.name : `${root}/${entry.name}`;
    if (entry.isSymbolicLink()) throw new Error(`Refusing linked source: ${path}`);
    return entry.isDirectory() ? sourceFiles(path) : [path];
  });
}
const git = (argv, opts = {}) => execFileSync('git', argv, { maxBuffer: 512 * 1024 * 1024, ...opts });
const hasGit = existsSync('.git');
if ((rev || authorRevs || args.includes('--history')) && !hasGit) throw new Error('--rev, --authors and --history need a Git checkout; use audit:public for source ZIPs.');

/** Read many objects with one git process. Returns Buffers (null when missing). */
function readObjects(oids) {
  if (!oids.length) return [];
  const out = git(['cat-file', '--batch'], { input: oids.join('\n') + '\n' });
  const res = [];
  let pos = 0;
  for (let k = 0; k < oids.length; k++) {
    const nl = out.indexOf(10, pos);
    const header = out.subarray(pos, nl).toString('utf8').split(' ');
    if (header[1] === 'missing') { res.push(null); pos = nl + 1; continue; }
    const size = Number(header[2]);
    res.push(out.subarray(nl + 1, nl + 1 + size));
    pos = nl + 1 + size + 1;
  }
  return res;
}

function denylist() {
  if (!hasGit) return [];
  try {
    const common = git(['rev-parse', '--path-format=absolute', '--git-common-dir'], { encoding: 'utf8' }).trim();
    const file = join(common, 'info', 'audit-denylist');
    if (!existsSync(file)) return [];
    return readFileSync(file, 'utf8').split(/\r?\n/).map(s => s.trim()).filter(s => s && !s.startsWith('#')).map(s => s.toLowerCase());
  } catch { return []; }
}
const privateTerms = denylist();

// Emails that are fine to publish: GitHub noreply, reserved example / invalid / test domains, git@github.com, Anthropic's noreply.
const okEmail = e => /@(users\.)?noreply\.github\.com$/i.test(e) || /@example\.(com|org|net)$/i.test(e) || /\.(invalid|test|example|localhost)$/i.test(e)
  || /^noreply@anthropic\.com$/i.test(e) || /^git@github\.com$/i.test(e);
const EMAIL = /[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}/g;
/** "icon@2x.png", "pkg@1.2.3/index.js": a file name, not an address */
const fileName = e => /\.(png|jpe?g|gif|svg|webp|ico|icns|m?js|tsx?|css|json|md|html?|rs|toml|ya?ml|lock|txt)$/i.test(e);
const CHECKS = [
  ['private key', /-----BEGIN (?:RSA |OPENSSH |EC )?PRIVATE KEY-----/],
  ['access token', /\b(?:ghp_|github_pat_|sk-proj-)[A-Za-z0-9_]{20,}/],
  ['API key', /\bsk-(?:ant-[A-Za-z0-9_-]{20,}|[A-Za-z0-9]{32,})/],
  // Tauri / minisign secret key: the plain header, the same header base64-encoded (how Tauri stores it), or the raw key line.
  // Split so this file does not match itself.
  ['updater signing key', new RegExp(['untrusted comment: (?:rsign|minisign) encrypted ' + 'secret key', 'dW50cnVzdGVkIGNvbW1lbnQ6IHJzaWdu' + 'IGVuY3J5cHRlZCBzZWNyZXQga2V5', '\\bRWRTY0' + 'Iy[A-Za-z0-9+/]{20,}'].join('|'))],
  ['sync credential', /\b(?:ccs_[A-Za-z0-9_-]{43}|CCI-[A-Za-z0-9_-]{16})\b/],
  ['deployment database id', /^\s*database_id\s*=\s*"[a-f0-9-]{32,}"/i],
  ['personal home path', /(?:\/Users\/(?!test(?:\/|\b)|example(?:\/|\b)|user(?:\/|\b)|runner(?:\/|\b)|Shared\/)[A-Za-z0-9._-]+\/|\b[A-Za-z]:\\+Users\\+(?!test\b|example\b|user\b|runner\b|public\b|default\b)[A-Za-z0-9._-]+)/i],
  ['local drive path', /(?<![A-Za-z0-9])[D-Z]:[\\/]+[A-Za-z0-9_.-]+/],
];

const failures = [];
const forbiddenFile = /(^|\/)(auth\.json|cloud-sync\.json|usage-sync\.json|local-usage\.json|local-usage-cache\.json|cloud-snapshots|\.dev\.vars[^/]*|wrangler\.local\.[^/]+|\.env(?!\.example)[^/]*|id_rsa|id_ed25519)(\/|$)|\.(sqlite3?|db|p12|pfx|pem|key)$/i;
function scanText(label, text) {
  for (const [index, line] of text.split('\n').entries()) {
    for (const [kind, pattern] of CHECKS) if (pattern.test(line)) failures.push(`${label}:${index + 1}: ${kind}`);
    for (const e of line.match(EMAIL) ?? []) if (!okEmail(e) && !fileName(e)) { failures.push(`${label}:${index + 1}: email address`); break; }
    const low = line.toLowerCase();
    if (privateTerms.some(t => low.includes(t))) failures.push(`${label}:${index + 1}: private term (local denylist)`);
  }
}
function scan(path, data, label = path) {
  if (forbiddenFile.test(path) || /(^|\/)\.research(\/|$)/.test(path)) failures.push(`${label}: forbidden runtime/credential file`);
  if (data.includes(0) || /\.(png|ico|icns|woff2?)$/i.test(path)) return;
  scanText(label, data.toString('utf8'));
}

let scanned = 0;
if (rev) {
  // One commit's files (what a push would publish), read straight from the object store
  const rows = git(['ls-tree', '-r', '-z', rev], { encoding: 'utf8' }).split('\0').filter(Boolean)
    .map(r => { const tab = r.indexOf('\t'); const [, type, oid] = r.slice(0, tab).split(' '); return { type, oid, path: r.slice(tab + 1) }; })
    .filter(r => r.type === 'blob');
  readObjects(rows.map(r => r.oid)).forEach((data, i) => { if (data) scan(rows[i].path, data); });
  scanned = rows.length;
} else {
  const paths = hasGit
    ? [...new Set(git(['ls-files', '--cached', '--others', '--exclude-standard', '-z'], { encoding: 'utf8' }).split('\0').filter(Boolean))]
    : sourceFiles();
  for (const path of paths) if (existsSync(path)) scan(path, readFileSync(path)); // 已删未提交的文件跳过
  scanned = paths.length;
}

let historyBlobs = 0;
if (args.includes('--history')) {
  const rows = git(['rev-list', '--objects', '--all'], { encoding: 'utf8' }).trim().split('\n')
    .map(row => { const space = row.indexOf(' '); return space < 0 ? null : { oid: row.slice(0, space), path: row.slice(space + 1) }; }).filter(Boolean);
  const types = git(['cat-file', '--batch-check'], { input: rows.map(r => r.oid).join('\n') + '\n', encoding: 'utf8' }).trim().split('\n').map(l => l.split(' ')[1]);
  const blobs = rows.filter((_, i) => types[i] === 'blob');
  readObjects(blobs.map(b => b.oid)).forEach((data, i) => { if (data) scan(blobs[i].path, data, `${blobs[i].path}@${blobs[i].oid.slice(0, 8)}`); });
  historyBlobs = blobs.length;
}

let commits = 0;
if (authorRevs) {
  // Every author and committer must be a GitHub noreply (or a reserved .invalid placeholder); messages get the same scan as files
  const log = git(['log', '--format=%H%x00%ae%x00%ce%x00%B%x01', ...authorRevs], { encoding: 'utf8' });
  for (const entry of log.split('\x01').map(s => s.replace(/^\n/, '')).filter(Boolean)) {
    const [sha, ae, ce, msg = ''] = entry.split('\0');
    const id = `commit ${sha.slice(0, 8)}`;
    for (const [who, e] of [['author', ae], ['committer', ce]]) if (!/@users\.noreply\.github\.com$/i.test(e) && !/\.invalid$/i.test(e)) failures.push(`${id}: ${who} email is not a GitHub noreply address`);
    scanText(`${id} message`, msg);
    commits++;
  }
}

if (failures.length) { console.error(failures.join('\n')); process.exitCode = 1; }
else console.log(`Publication audit passed (${scanned} source files${rev ? ` at ${rev.slice(0, 12)}` : ''}, ${historyBlobs} historical blobs, ${commits} commits; ${privateTerms.length ? 'local denylist on' : 'no local denylist'}; manual review still required).`);
