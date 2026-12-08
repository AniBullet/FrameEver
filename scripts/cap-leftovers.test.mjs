import assert from "node:assert/strict";
import test from "node:test";
import {
	allowProblems,
	applyAllow,
	capLeftovers,
	RULES,
	scanText,
} from "./cap-leftovers.mjs";

function rulesHit(text, file = "a.rs") {
	return scanText(file, text).map((hit) => hit.rule);
}

test("Cap names, words, hosts and extensions are reported", () => {
	assert.deepEqual(rulesHit("let cap_dir = 1;"), ["cap-name"]);
	assert.deepEqual(rulesHit('const CAP_APP_ID: &str = "x";'), ["cap-name"]);
	assert.deepEqual(rulesHit("struct CapWindowId;"), ["cap-name"]);
	assert.deepEqual(rulesHit("Open Cap to record"), ["cap-word"]);
	assert.deepEqual(rulesHit("https://cap.so/s/abc"), ["cap-upstream"]);
	assert.deepEqual(rulesHit("see CapSoftware/Cap").sort(), [
		"cap-name",
		"cap-upstream",
		"cap-word",
	]);
	assert.deepEqual(rulesHit('PathBuf::from("Demo.cap")'), ["cap-extension"]);
});

test("cloud features are reported", () => {
	assert.deepEqual(rulesHit("fn upload_chunk() {}"), ["cloud-upload"]);
	assert.deepEqual(rulesHit("copy the share link"), ["cloud-share"]);
	assert.deepEqual(rulesHit('"sharing": null'), ["cloud-share"]);
	assert.deepEqual(rulesHit("organization_id: None"), ["cloud-share"]);
});

test("ordinary words that contain cap are not reported", () => {
	assert.deepEqual(rulesHit("capture, capacity, keycap, caption, recap"), []);
	assert.deepEqual(rulesHit("self.cap = 4; let max_cap = 3;"), []);
	assert.deepEqual(rulesHit("cap the volume at 1.0"), []);
});

test("a file named after Cap is reported by its path", () => {
	assert.deepEqual(
		scanText("scripts/capbench.py", "").map((hit) => hit.rule),
		["cap-file"],
	);
	assert.deepEqual(scanText("src/capture.rs", ""), []);
	assert.deepEqual(scanText("src/captions.rs", ""), []);
});

test("an allowlist entry hides only the hits it names and goes stale when unused", () => {
	const hits = [
		{ file: "a.rs", line: 1, rule: "cloud-upload", text: "texture upload" },
		{ file: "a.rs", line: 2, rule: "cloud-upload", text: "upload the video" },
		{ file: "b.rs", line: 1, rule: "cloud-upload", text: "texture upload" },
	];
	const allow = [
		{
			index: 0,
			rules: ["cloud-upload"],
			files: /^a\.rs$/,
			text: /texture/,
			reason: "GPU texture upload",
			used: 0,
		},
		{
			index: 1,
			rules: ["cap-word"],
			files: /^c\.rs$/,
			text: null,
			reason: "nothing matches this",
			used: 0,
		},
	];
	const { open, stale } = applyAllow(hits, allow);
	assert.deepEqual(
		open.map((hit) => `${hit.file}:${hit.line}`),
		["a.rs:2", "b.rs:1"],
	);
	assert.deepEqual(
		stale.map((entry) => entry.index),
		[1],
	);
});

test("an allowlist entry needs a reason", () => {
	assert.deepEqual(
		allowProblems([
			{ index: 3, reason: "" },
			{ index: 4, reason: "GPU texture upload" },
		]),
		["entry 3 has no reason"],
	);
});

test("every rule has an id and a description", () => {
	for (const rule of RULES) {
		assert.ok(rule.id && rule.what);
	}
});

test("the repository has no Cap leftovers outside scripts/cap-allow.json", () => {
	const { open, stale, problems } = capLeftovers();
	assert.deepEqual(
		open.map((hit) => `${hit.file}:${hit.line}: [${hit.rule}]`),
		[],
		"Run `node scripts/cap-leftovers.mjs` for the list.",
	);
	assert.deepEqual(
		stale.map((entry) => entry.index),
		[],
		"Delete the stale entries from scripts/cap-allow.json.",
	);
	assert.deepEqual(problems, []);
});
