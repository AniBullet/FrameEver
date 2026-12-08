import { spawnSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const ALLOW_FILE = path.join(root, "scripts", "cap-allow.json");

const SELF = new Set([
	"scripts/cap-leftovers.mjs",
	"scripts/cap-leftovers.test.mjs",
	"scripts/cap-allow.json",
]);

const SKIPPED = [
	/(^|\/)Cargo\.lock$/,
	/(^|\/)pnpm-lock\.yaml$/,
	/\.(png|jpe?g|gif|webp|ico|icns|bmp|ttf|otf|woff2?|mp4|mov|webm|wav|mp3|ogg|bin|onnx|zip|gz|7z|pdf|dll|exe|node|ts)$/i,
];

export const RULES = [
	{
		id: "cap-name",
		what: "a Cap-named identifier, binary, log target or temp folder (cap_x, CAP_X, cap-x, CapX)",
		pattern: /\bcap_[A-Za-z0-9]|\bCAP_[A-Z0-9]|\bcap-[a-z]|\bCap[A-Z][a-z]/,
	},
	{
		id: "cap-word",
		what: "the word Cap in copy, docs or comments",
		pattern: /\bCap\b/,
	},
	{
		id: "cap-upstream",
		what: "CapSoftware, cap.so and other upstream hosts",
		pattern: /CapSoftware|capsoftware|\bcap\.(?:so|link|dev)\b/,
	},
	{
		id: "cap-extension",
		what: "the old .cap project extension",
		pattern: /(?<!\bself)(?<!\bthis)\.cap(?=["'`\\/)\]\s,;:]|$)/,
	},
	{
		id: "cloud-upload",
		what: "uploads (FrameEver never uploads media; GPU texture uploads are allowlisted)",
		pattern: /upload/i,
	},
	{
		id: "cloud-share",
		what: "share links, sharing metadata, sign-in, organizations, webhooks, S3 URLs",
		pattern:
			/share[ _-]?link|share_id|share_url|"sharing"|\bsharing:|\.sharing\b|SharingMeta|\bsign[ _-]?in\b|\bsigned[ _-]in\b|organi[sz]ation|webhook|\bs3\b/i,
	},
	{
		id: "cap-file",
		what: "a file path named after Cap",
		pattern: /(^|\/)cap[-_.]|(^|\/)capbench|[-_]cap[-_.][a-z]/,
		onPath: true,
	},
];

export function loadAllow(file = ALLOW_FILE) {
	if (!existsSync(file)) return [];
	const raw = JSON.parse(readFileSync(file, "utf8"));
	return (raw.entries ?? []).map((entry, index) => ({
		index,
		rules: entry.rules ?? [entry.rule],
		files: new RegExp(entry.files),
		text: entry.text ? new RegExp(entry.text) : null,
		reason: entry.reason,
		used: 0,
	}));
}

export function trackedFiles() {
	const result = spawnSync("git", ["ls-files", "-z"], {
		cwd: root,
		encoding: "utf8",
		maxBuffer: 256 * 1024 * 1024,
	});
	if (result.status !== 0) throw new Error(result.stderr);
	return result.stdout
		.split("\0")
		.filter(Boolean)
		.filter((file) => existsSync(path.join(root, file)))
		.filter(
			(file) => !SELF.has(file) && !SKIPPED.some((skip) => skip.test(file)),
		);
}

export function scanText(file, text, rules = RULES) {
	const hits = [];
	const lines = text.split(/\r?\n/);
	for (let index = 0; index < lines.length; index += 1) {
		for (const rule of rules) {
			if (rule.onPath) continue;
			if (rule.pattern.test(lines[index])) {
				hits.push({ file, line: index + 1, rule: rule.id, text: lines[index] });
			}
		}
	}
	for (const rule of rules) {
		if (rule.onPath && rule.pattern.test(file)) {
			hits.push({ file, line: 0, rule: rule.id, text: file });
		}
	}
	return hits;
}

export function scanRepo(files = trackedFiles()) {
	const hits = [];
	for (const file of files) {
		const buffer = readFileSync(path.join(root, file));
		if (buffer.includes(0)) continue;
		hits.push(...scanText(file, buffer.toString("utf8")));
	}
	return hits;
}

export function applyAllow(hits, allow) {
	const open = [];
	for (const hit of hits) {
		const entry = allow.find(
			(candidate) =>
				candidate.rules.includes(hit.rule) &&
				candidate.files.test(hit.file) &&
				(!candidate.text || candidate.text.test(hit.text)),
		);
		if (entry) entry.used += 1;
		else open.push(hit);
	}
	const stale = allow.filter((entry) => entry.used === 0);
	return { open, stale };
}

export function allowProblems(allow) {
	return allow
		.filter((entry) => !entry.reason || entry.reason.trim().length < 12)
		.map((entry) => `entry ${entry.index} has no reason`);
}

export function capLeftovers({ all = false } = {}) {
	const hits = scanRepo();
	const allow = loadAllow();
	if (all) return { hits, open: hits, stale: [], problems: [] };
	const { open, stale } = applyAllow(hits, allow);
	return { hits, open, stale, problems: allowProblems(allow) };
}

function main(argv) {
	const all = argv.includes("--all");
	const summary = argv.includes("--summary");
	const { hits, open, stale, problems } = capLeftovers({ all });
	if (summary) {
		const counts = new Map();
		for (const hit of open) {
			const key = `${hit.rule}\t${hit.file}`;
			counts.set(key, (counts.get(key) ?? 0) + 1);
		}
		for (const [key, count] of [...counts].sort((a, b) => b[1] - a[1])) {
			console.log(`${count}\t${key}`);
		}
		console.log(
			`${open.length} hits in ${new Set(open.map((h) => h.file)).size} files`,
		);
		return 0;
	}
	for (const hit of open) {
		console.log(
			`${hit.file}:${hit.line}: [${hit.rule}] ${hit.text.trim().slice(0, 140)}`,
		);
	}
	for (const entry of stale) {
		console.log(
			`scripts/cap-allow.json: entry ${entry.index} (${entry.rules.join(",")} ${entry.files.source}) matches nothing. Delete it.`,
		);
	}
	for (const problem of problems)
		console.log(`scripts/cap-allow.json: ${problem}`);
	if (open.length || stale.length || problems.length) {
		console.log(
			`\n${open.length} Cap leftover(s) of ${hits.length} found. Delete the code if it served Cap's cloud, rename or reword it as FrameEver's own, or add an entry with a reason to scripts/cap-allow.json.`,
		);
		return 1;
	}
	console.log("No Cap leftovers outside scripts/cap-allow.json.");
	return 0;
}

if (
	process.argv[1] &&
	path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
	process.exitCode = main(process.argv.slice(2));
}
