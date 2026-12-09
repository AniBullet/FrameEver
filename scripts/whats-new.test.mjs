import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import {
	BUDGET,
	browserCandidates,
	checkBudget,
	clipFiles,
	clipPath,
	findBrowser,
	frameTimes,
	mediaRoot,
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
