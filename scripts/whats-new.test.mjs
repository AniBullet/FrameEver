import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
	BUDGET,
	browserCandidates,
	checkBudget,
	checkReleaseMedia,
	checkReleaseNotes,
	clipFiles,
	clipPath,
	findBrowser,
	frameTimes,
	mediaRoot,
	parseHighlights,
	staleVersionDirs,
	webpTimeline,
} from "./whats-new.mjs";

const riff = (chunks) => {
	const body = Buffer.concat(chunks);
	const head = Buffer.alloc(12);
	head.write("RIFF", 0);
	head.writeUInt32LE(body.length + 4, 4);
	head.write("WEBP", 8);
	return Buffer.concat([head, body]);
};

const chunk = (fourcc, data) => {
	const head = Buffer.alloc(8);
	head.write(fourcc, 0);
	head.writeUInt32LE(data.length, 4);
	const pad = data.length % 2 ? Buffer.alloc(1) : Buffer.alloc(0);
	return Buffer.concat([head, data, pad]);
};

const vp8x = (width, height, flags) => {
	const data = Buffer.alloc(10);
	data.writeUInt8(flags, 0);
	data.writeUIntLE(width - 1, 4, 3);
	data.writeUIntLE(height - 1, 7, 3);
	return chunk("VP8X", data);
};

const anmf = (ms) => {
	const data = Buffer.alloc(16);
	data.writeUIntLE(ms, 12, 3);
	return chunk("ANMF", Buffer.concat([data, chunk("VP8 ", Buffer.alloc(5))]));
};

test("the browser override comes first, then Edge, then Chrome, per platform", () => {
	const win = browserCandidates("win32", {
		FRAMEEVER_BROWSER: "C:\\x\\brave.exe",
		ProgramFiles: "C:\\Program Files",
		"ProgramFiles(x86)": "C:\\Program Files (x86)",
		LOCALAPPDATA: "C:\\Users\\a\\AppData\\Local",
	});
	assert.equal(win[0], "C:\\x\\brave.exe");
	const edge = win.findIndex((p) => p.includes("msedge.exe"));
	const chrome = win.findIndex((p) => p.includes("chrome.exe"));
	assert.ok(edge > 0 && chrome > edge);
	assert.ok(win.every((p) => p.endsWith(".exe")));

	const mac = browserCandidates("darwin", {});
	assert.ok(mac[0].includes("Microsoft Edge"));
	assert.ok(mac.some((p) => p.includes("Google Chrome")));

	const linux = browserCandidates("linux", {});
	assert.deepEqual(linux.slice(0, 2), ["microsoft-edge", "google-chrome"]);
	assert.ok(linux.includes("chromium"));
});

test("findBrowser returns the first candidate that exists and says what it tried", () => {
	const env = { FRAMEEVER_BROWSER: "/custom/chrome" };
	const present = new Set(["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"]);
	assert.equal(
		findBrowser("darwin", env, (p) => present.has(p)),
		"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
	);
	present.add("/custom/chrome");
	assert.equal(
		findBrowser("darwin", env, (p) => present.has(p)),
		"/custom/chrome",
	);
	assert.throws(
		() => findBrowser("linux", {}, () => false),
		/FRAMEEVER_BROWSER/,
	);
});

test("clips are numbered by scene position under the version folder", () => {
	assert.deepEqual(clipFiles(5), ["1.webp", "2.webp", "3.webp", "4.webp", "5.webp"]);
	assert.deepEqual(clipFiles(0), []);
	assert.equal(
		clipPath("1.2.0", 3),
		path.join(mediaRoot, "1.2.0", "3.webp"),
	);
	assert.throws(() => clipPath("1.2.0", 0), /position/);
});

test("frame times cover one loop without repeating the first frame", () => {
	const times = frameTimes(6000, 20);
	assert.equal(times.length, 120);
	assert.equal(times[0], 0);
	assert.equal(times[1], 50);
	assert.equal(times.at(-1), 5950);
	assert.throws(() => frameTimes(6000, 7), /whole number of milliseconds/);
});

test("the budget names every clip and the total that is over", () => {
	assert.deepEqual(checkBudget([100_000, 590_000, 599_999]), []);
	const clipOver = checkBudget([100_000, BUDGET.clip + 1]);
	assert.equal(clipOver.length, 1);
	assert.match(clipOver[0], /2\.webp/);
	const totalOver = checkBudget(Array(6).fill(BUDGET.clip));
	assert.ok(totalOver.some((line) => /total/i.test(line)));
	assert.equal(BUDGET.clip, 600_000);
	assert.equal(BUDGET.total, 3_000_000);
});

test("only the newest version's folder is kept", () => {
	assert.deepEqual(
		staleVersionDirs(["1.1.6", "1.2.0", "README.md", "1.2.0-beta.1"], "1.2.0"),
		["1.1.6", "README.md", "1.2.0-beta.1"],
	);
	assert.deepEqual(staleVersionDirs(["1.2.0"], "1.2.0"), []);
});

test("a WebP file's frame delays and size are read from its chunks", () => {
	const file = riff([vp8x(800, 450, 0x12), anmf(50), anmf(50), anmf(120)]);
	assert.deepEqual(webpTimeline(file), {
		width: 800,
		height: 450,
		animated: true,
		delays: [50, 50, 120],
		totalMs: 220,
	});
	const still = riff([vp8x(800, 450, 0), chunk("VP8 ", Buffer.alloc(8))]);
	assert.equal(webpTimeline(still).animated, false);
	assert.throws(() => webpTimeline(Buffer.from("not a webp file at all")), /WebP/);
});

const SECTION = `对比轨和空白项目。

### 亮点
- **对比轨**：主轨下方再放一个片段
- **空白项目**：不用先录制就能新建

### Highlights
Compare two clips.

- **Comparison track**: play a second clip under the main track
- **Blank projects**: start without a recording

### 新增
- 别的
`;

const animatedClip = (padding = 0) =>
	Buffer.concat([
		riff([
			vp8x(800, 450, 0x12),
			chunk("ANMF", Buffer.concat([Buffer.alloc(12), Buffer.from([0x64, 0, 0]), Buffer.alloc(padding)])),
		]),
	]);

const mediaDir = (names) => {
	const dir = mkdtempSync(path.join(os.tmpdir(), "whats-new-"));
	for (const [version, file, bytes] of names) {
		mkdirSync(path.join(dir, version), { recursive: true });
		writeFileSync(path.join(dir, version, file), bytes);
	}
	return dir;
};

test("highlight blocks are read in both languages with the English headline", () => {
	const parsed = parseHighlights(SECTION);
	assert.deepEqual(parsed.zh, [
		{ title: "对比轨", line: "主轨下方再放一个片段" },
		{ title: "空白项目", line: "不用先录制就能新建" },
	]);
	assert.deepEqual(parsed.en.map((item) => item.title), [
		"Comparison track",
		"Blank projects",
	]);
	assert.equal(parsed.headlineEn, "Compare two clips.");
	assert.deepEqual(parseHighlights("### 新增\n- 别的\n"), {
		zh: [],
		en: [],
		headlineEn: "",
	});
});

test("release notes are one short line each", () => {
	assert.deepEqual(
		checkReleaseNotes("一句话说清这一版。\n\n### 新增\n- 视频轨不限条数\n\n### 修复\n- 标题栏图标被挤压\n"),
		[],
	);
	const long = checkReleaseNotes(
		"短。\n\n### 改进\n- 新内容窗口侧栏收窄，画面更大，说明和继续并成一行，看起来更舒服\n",
	).join("\n");
	assert.match(long, /新内容窗口侧栏收窄/);
	const preamble = checkReleaseNotes(
		"对比轨换成视频轨，想放几条放几条；Studio 录制中也能开关按键记录，关着的那段不记。\n\n### 新增\n- 一条\n",
	).join("\n");
	assert.match(preamble, /first line/);
	assert.deepEqual(
		checkReleaseNotes(
			"短。\n\n### 亮点\n- **对比轨**：两段视频同屏，左右、上下、画中画或擦除\n\n### Highlights\nCompare two clips.\n\n- **Comparison track**: two clips at once, side by side, stacked or wiped\n",
		),
		[],
	);
});

test("a version without highlights needs no media", () => {
	const dir = mediaDir([]);
	assert.deepEqual(checkReleaseMedia("### 新增\n- 别的\n", "1.2.0", dir), []);
	rmSync(dir, { recursive: true });
});

test("a release with matching media passes", () => {
	const dir = mediaDir([
		["1.2.0", "1.webp", animatedClip()],
		["1.2.0", "2.webp", animatedClip()],
	]);
	assert.deepEqual(checkReleaseMedia(SECTION, "1.2.0", dir), []);
	rmSync(dir, { recursive: true });
});

test("the release check names a highlight with no clip", () => {
	const dir = mediaDir([["1.2.0", "1.webp", animatedClip()]]);
	const problems = checkReleaseMedia(SECTION, "1.2.0", dir);
	assert.equal(problems.length, 1);
	assert.match(problems[0], /2\.webp/);
	rmSync(dir, { recursive: true });
});

test("the release check rejects an over-budget clip and a still image", () => {
	const dir = mediaDir([
		["1.2.0", "1.webp", animatedClip(BUDGET.clip)],
		["1.2.0", "2.webp", riff([vp8x(800, 450, 0x10)])],
	]);
	const problems = checkReleaseMedia(SECTION, "1.2.0", dir).join("\n");
	assert.match(problems, /1\.webp.*clip budget/);
	assert.match(problems, /2\.webp.*not animated/);
	rmSync(dir, { recursive: true });
});

test("the release check rejects extra clips and another version's media", () => {
	const dir = mediaDir([
		["1.2.0", "1.webp", animatedClip()],
		["1.2.0", "2.webp", animatedClip()],
		["1.2.0", "3.webp", animatedClip()],
		["1.1.6", "1.webp", animatedClip()],
	]);
	const problems = checkReleaseMedia(SECTION, "1.2.0", dir).join("\n");
	assert.match(problems, /3\.webp/);
	assert.match(problems, /1\.1\.6/);
	rmSync(dir, { recursive: true });
});

test("the release check enforces the highlight limits", () => {
	const dir = mediaDir([]);
	const lines = Array.from({ length: 6 }, (_, i) => `- **标题${i}**：一句话`);
	const six = checkReleaseMedia(`### 亮点\n${lines.join("\n")}\n`, "1.2.0", dir);
	assert.match(six.join("\n"), /at most 5/);
	const long = checkReleaseMedia(
		"### 亮点\n- **标签太长了啊啊**：一句话\n",
		"1.2.0",
		dir,
	);
	assert.match(long.join("\n"), /6 characters/);
	const words = checkReleaseMedia(
		"### 亮点\n- **标签**：一句话\n\n### Highlights\n- **One two three four**: a line\n",
		"1.2.0",
		dir,
	);
	assert.match(words.join("\n"), /3 words/);
	const mismatch = checkReleaseMedia(
		"### 亮点\n- **一**：x\n- **二**：y\n\n### Highlights\n- **One**: a\n",
		"1.2.0",
		dir,
	);
	assert.match(mismatch.join("\n"), /same number/);
	const english = checkReleaseMedia(
		"### 亮点\n- **AI agent**：一句话\n",
		"1.2.0",
		dir,
	);
	assert.doesNotMatch(english.join("\n"), /characters|words/);
	rmSync(dir, { recursive: true });
});

test("the release check rejects a highlight sentence that does not fit one line", () => {
	const dir = mediaDir([]);
	const zhLimit = "字".repeat(24);
	const enLimit = Array.from({ length: 12 }, () => "word").join(" ");
	const fits = checkReleaseMedia(
		`### 亮点\n- **标题**：${zhLimit}\n\n### Highlights\n- **Title**: ${enLimit}\n`,
		"1.2.0",
		dir,
	);
	assert.doesNotMatch(fits.join("\n"), /characters|words/);
	const zh = checkReleaseMedia(
		`### 亮点\n- **标题**：${zhLimit}字\n`,
		"1.2.0",
		dir,
	);
	assert.match(zh.join("\n"), /"标题" line is over 24 characters/);
	const en = checkReleaseMedia(
		`### Highlights\n- **Title**: ${enLimit} word\n`,
		"1.2.0",
		dir,
	);
	assert.match(en.join("\n"), /"Title" line is over 12 words/);
	rmSync(dir, { recursive: true });
});
