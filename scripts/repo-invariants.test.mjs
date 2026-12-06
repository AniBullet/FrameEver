import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import {
	pushRemoteProblem,
	root,
	UPSTREAM_PUSH_URL,
	upstreamGuardProblems,
} from "./fe.mjs";

const LINUX_CFG = /target_os\s*=\s*"linux"|cfg\(\s*linux\s*\)/;

function linuxCfgHits(text, file) {
	const hits = [];
	const lines = text.split(/\r?\n/);
	for (let index = 0; index < lines.length; index += 1) {
		if (LINUX_CFG.test(lines[index])) hits.push(`${file}:${index + 1}`);
	}
	return hits;
}

function walkSources(dir, hits) {
	for (const entry of readdirSync(dir, { withFileTypes: true })) {
		if (entry.name === "target" || entry.name === "node_modules") continue;
		const full = path.join(dir, entry.name);
		if (entry.isDirectory()) {
			walkSources(full, hits);
			continue;
		}
		if (!entry.name.endsWith(".rs") && !entry.name.endsWith(".toml")) continue;
		const relative = path.relative(root, full).split(path.sep).join("/");
		hits.push(...linuxCfgHits(readFileSync(full, "utf8"), relative));
	}
}

test("a Linux target cfg is reported as a hit", () => {
	assert.deepEqual(
		linuxCfgHits('#[cfg(target_os = "linux")]\nfn hidden() {}\n', "a.rs"),
		["a.rs:1"],
	);
	assert.deepEqual(linuxCfgHits('#[cfg(target_os = "macos")]\n', "a.rs"), []);
	assert.deepEqual(linuxCfgHits("cfg(linux)\n", "a.rs"), ["a.rs:1"]);
});

test("first-party Rust and Cargo manifests have no Linux target", () => {
	const hits = [];
	for (const dir of ["apps", "crates", "scripts"]) {
		walkSources(path.join(root, dir), hits);
	}
	assert.deepEqual(
		hits,
		[],
		`Linux is not a target (ADR-0008). Delete the cfg; do not add a Linux branch.\n${hits.join("\n")}`,
	);
});

const blocked = `upstream\thttps://github.com/CapSoftware/Cap.git (fetch)
upstream\t${UPSTREAM_PUSH_URL} (push)`;

test("an upstream push URL that can reach Cap is rejected", () => {
	const open = `upstream\thttps://github.com/CapSoftware/Cap.git (fetch)
upstream\thttps://github.com/CapSoftware/Cap.git (push)`;
	const problems = upstreamGuardProblems(open, "--no-tags");
	assert.equal(problems.length, 1);
	assert.match(problems[0], new RegExp(UPSTREAM_PUSH_URL));
});

test("a missing upstream tagOpt is rejected when the remote exists", () => {
	const problems = upstreamGuardProblems(blocked, null);
	assert.equal(problems.length, 1);
	assert.match(problems[0], /tagOpt/);
});

test("no upstream remote is not a push problem", () => {
	assert.deepEqual(
		upstreamGuardProblems(
			"origin\thttps://github.com/AniBullet/FrameEver.git (fetch)\norigin\thttps://github.com/AniBullet/FrameEver.git (push)",
			null,
		),
		[],
	);
});

test("a disabled upstream push URL with tag fetch off is accepted", () => {
	assert.deepEqual(upstreamGuardProblems(blocked, "--no-tags"), []);
});

test("a push to CapSoftware/Cap is refused", () => {
	assert.match(
		pushRemoteProblem("upstream", "https://github.com/CapSoftware/Cap.git"),
		/read-only/,
	);
	assert.match(
		pushRemoteProblem("origin", "https://github.com/CapSoftware/Cap.git"),
		/read-only/,
	);
	assert.equal(
		pushRemoteProblem("origin", "https://github.com/AniBullet/FrameEver.git"),
		null,
	);
	assert.equal(pushRemoteProblem(true, undefined), null);
	const hook = spawnSync(
		process.execPath,
		[
			"scripts/fe.mjs",
			"privacy",
			"--hook",
			"upstream",
			"https://github.com/CapSoftware/Cap.git",
		],
		{ cwd: root, encoding: "utf8" },
	);
	assert.equal(hook.status, 1);
	assert.match(hook.stderr, /read-only/);
});
