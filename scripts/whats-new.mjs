import { spawn, spawnSync } from "node:child_process";
import {
	existsSync,
	mkdirSync,
	mkdtempSync,
	readdirSync,
	readFileSync,
	renameSync,
	rmSync,
	statSync,
	writeFileSync,
} from "node:fs";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
export const mediaRoot = path.join(
	root,
	"apps",
	"desktop-gpui",
	"assets",
	"whats-new",
);
const workRoot = path.join(root, "target", "whats-new");
const capturePage = path.join(
	root,
	"docs",
	"design",
	"surfaces",
	"whats-new-media.html",
);

export const BUDGET = { clip: 600_000, total: 3_000_000 };
const STAGE = { width: 960, height: 540 };
const DEFAULTS = { fps: 20, quality: 70, width: 800 };
const VERSION = /^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/;

export function browserCandidates(platform = process.platform, env = process.env) {
	const override = env.FRAMEEVER_BROWSER ? [env.FRAMEEVER_BROWSER] : [];
	if (platform === "win32") {
		const join = path.win32.join;
		const programs = [
			env.ProgramFiles ?? "C:\\Program Files",
			env["ProgramFiles(x86)"] ?? "C:\\Program Files (x86)",
		];
		const local = env.LOCALAPPDATA ?? "";
		return [
			...override,
			...programs.map((base) =>
				join(base, "Microsoft", "Edge", "Application", "msedge.exe"),
			),
			...programs.map((base) =>
				join(base, "Google", "Chrome", "Application", "chrome.exe"),
			),
			...(local
				? [join(local, "Google", "Chrome", "Application", "chrome.exe")]
				: []),
		];
	}
	if (platform === "darwin") {
		return [
			...override,
			"/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
			"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
			"/Applications/Chromium.app/Contents/MacOS/Chromium",
		];
	}
	return [
		...override,
		"microsoft-edge",
		"google-chrome",
		"google-chrome-stable",
		"chromium",
		"chromium-browser",
	];
}

function onPath(name) {
	const finder = process.platform === "win32" ? "where" : "which";
	return spawnSync(finder, [name], { stdio: "ignore" }).status === 0;
}

export function findBrowser(
	platform = process.platform,
	env = process.env,
	exists = (candidate) =>
		path.isAbsolute(candidate) ? existsSync(candidate) : onPath(candidate),
) {
	const tried = browserCandidates(platform, env);
	const found = tried.find((candidate) => exists(candidate));
	if (!found) {
		throw new Error(
			`No Edge or Chrome found. Install one or set FRAMEEVER_BROWSER to its executable. Looked in:\n  ${tried.join("\n  ")}`,
		);
	}
	return found;
}

export function findFfmpeg(env = process.env, exists = existsSync) {
	const exe = process.platform === "win32" ? "ffmpeg.exe" : "ffmpeg";
	const own = path.join(root, "target", "ffmpeg", "bin", exe);
	const candidates = [env.FRAMEEVER_FFMPEG, own].filter(Boolean);
	const found = candidates.find((candidate) => exists(candidate));
	if (found) return found;
	if (onPath("ffmpeg")) return "ffmpeg";
	throw new Error(
		"ffmpeg not found. Run pnpm fe setup, put ffmpeg on PATH, or set FRAMEEVER_FFMPEG.",
	);
}

export function clipFiles(count) {
	return Array.from({ length: count }, (_, i) => `${i + 1}.webp`);
}

export function clipPath(version, position) {
	if (!Number.isInteger(position) || position < 1) {
		throw new Error(`Clip position starts at 1, got ${position}`);
	}
	return path.join(mediaRoot, version, `${position}.webp`);
}

export function frameTimes(loopMs, fps) {
	const step = 1000 / fps;
	if (!Number.isInteger(step)) {
		throw new Error(
			`${fps} fps is not a whole number of milliseconds per frame (use 10, 20, 25 or 50)`,
		);
	}
	return Array.from({ length: Math.floor(loopMs / step) }, (_, i) => i * step);
}

export function checkBudget(sizes) {
	const problems = sizes.flatMap((size, i) =>
		size > BUDGET.clip
			? [`${i + 1}.webp is ${size} bytes, over the ${BUDGET.clip} byte clip budget`]
			: [],
	);
	const total = sizes.reduce((sum, size) => sum + size, 0);
	if (total > BUDGET.total) {
		problems.push(
			`Total is ${total} bytes, over the ${BUDGET.total} byte release budget`,
		);
	}
	return problems;
}

export function staleVersionDirs(entries, version) {
	return entries.filter((entry) => entry !== version);
}

export function webpTimeline(buffer) {
	if (
		buffer.length < 12 ||
		buffer.toString("ascii", 0, 4) !== "RIFF" ||
		buffer.toString("ascii", 8, 12) !== "WEBP"
	) {
		throw new Error("Not a WebP file");
	}
	const out = { width: 0, height: 0, animated: false, delays: [], totalMs: 0 };
	let offset = 12;
	while (offset + 8 <= buffer.length) {
		const fourcc = buffer.toString("ascii", offset, offset + 4);
		const size = buffer.readUInt32LE(offset + 4);
		const data = offset + 8;
		if (fourcc === "VP8X") {
			out.animated = (buffer[data] & 0x02) !== 0;
			out.width = buffer.readUIntLE(data + 4, 3) + 1;
			out.height = buffer.readUIntLE(data + 7, 3) + 1;
		} else if (fourcc === "ANMF") {
			out.delays.push(buffer.readUIntLE(data + 12, 3));
		}
		offset = data + size + (size % 2);
	}
	out.totalMs = out.delays.reduce((sum, ms) => sum + ms, 0);
	return out;
}

async function connect(url) {
	const socket = new WebSocket(url);
	await new Promise((resolve, reject) => {
		socket.addEventListener("open", resolve, { once: true });
		socket.addEventListener(
			"error",
			() => reject(new Error("Couldn't connect to the browser's DevTools port")),
			{ once: true },
		);
	});
	let next = 0;
	const pending = new Map();
	socket.addEventListener("message", (event) => {
		const message = JSON.parse(event.data);
		const waiting = pending.get(message.id);
		if (!waiting) return;
		pending.delete(message.id);
		if (message.error) waiting.reject(new Error(message.error.message));
		else waiting.resolve(message.result);
	});
	return {
		send: (method, params = {}, sessionId) =>
			new Promise((resolve, reject) => {
				next += 1;
				pending.set(next, { resolve, reject });
				socket.send(JSON.stringify({ id: next, method, params, sessionId }));
			}),
		close: () => socket.close(),
	};
}

async function launchBrowser(executable) {
	mkdirSync(workRoot, { recursive: true });
	const profile = mkdtempSync(path.join(workRoot, "profile-"));
	const child = spawn(
		executable,
		[
			"--headless=new",
			"--remote-debugging-port=0",
			`--user-data-dir=${profile}`,
			"--no-first-run",
			"--no-default-browser-check",
			"--disable-extensions",
			"--disable-gpu",
			"--hide-scrollbars",
			"--mute-audio",
			"--allow-file-access-from-files",
			"--force-color-profile=srgb",
			"--font-render-hinting=none",
			"--disable-lcd-text",
			"about:blank",
		],
		{ stdio: "ignore" },
	);
	const portFile = path.join(profile, "DevToolsActivePort");
	const started = Date.now();
	while (!existsSync(portFile)) {
		if (
			(child.exitCode !== null && child.exitCode !== 0) ||
			Date.now() - started > 20_000
		) {
			throw new Error(`${executable} did not open a DevTools port`);
		}
		await new Promise((resolve) => setTimeout(resolve, 100));
	}
	const [port, socketPath] = readFileSync(portFile, "utf8").trim().split("\n");
	const browser = await connect(`ws://127.0.0.1:${port}${socketPath}`);
	const close = async () => {
		await browser.send("Browser.close").catch(() => {});
		browser.close();
		child.kill();
		for (let attempt = 0; attempt < 20; attempt += 1) {
			await new Promise((resolve) => setTimeout(resolve, 500));
			try {
				rmSync(profile, { recursive: true, force: true });
				return;
			} catch {}
		}
		console.warn(`Left the browser profile behind: ${profile}`);
	};
	return { browser, close };
}

async function captureScene(browser, index, options, frames) {
	const { targetId } = await browser.send("Target.createTarget", {
		url: `${pathToFileURL(capturePage).href}#scene=${index}`,
	});
	const { sessionId } = await browser.send("Target.attachToTarget", {
		targetId,
		flatten: true,
	});
	const call = (method, params) => browser.send(method, params, sessionId);
	const run = async (expression) => {
		const result = await call("Runtime.evaluate", {
			expression,
			awaitPromise: true,
			returnByValue: true,
		});
		if (result.exceptionDetails) {
			throw new Error(
				`Scene ${index}: ${result.exceptionDetails.exception?.description ?? result.exceptionDetails.text}`,
			);
		}
		return result.result.value;
	};
	await call("Emulation.setDeviceMetricsOverride", {
		...STAGE,
		deviceScaleFactor: 1,
		mobile: false,
	});
	const started = Date.now();
	while (!(await run("Boolean(window.__wn)"))) {
		if (Date.now() - started > 15_000) {
			throw new Error(`Scene ${index} did not load; open ${capturePage}`);
		}
		await new Promise((resolve) => setTimeout(resolve, 100));
	}
	const count = await run("__wn.count");
	const loop = await run("__wn.loop");
	await run("__wn.settle()");
	const times = frameTimes(loop, options.fps);
	const scale = options.width / STAGE.width;
	for (const [i, t] of times.entries()) {
		await run(`__wn.seek(${t})`);
		const shot = await call("Page.captureScreenshot", {
			format: "png",
			clip: { x: 0, y: 0, ...STAGE, scale },
		});
		writeFileSync(
			path.join(frames, `${String(i).padStart(4, "0")}.png`),
			Buffer.from(shot.data, "base64"),
		);
	}
	await browser.send("Target.closeTarget", { targetId });
	return { count, loop, frames: times.length };
}

function encode(ffmpeg, frames, out, options) {
	const result = spawnSync(
		ffmpeg,
		[
			"-y",
			"-v",
			"error",
			"-framerate",
			String(options.fps),
			"-i",
			path.join(frames, "%04d.png"),
			"-c:v",
			"libwebp_anim",
			"-lossless",
			"0",
			"-q:v",
			String(options.quality),
			"-compression_level",
			"6",
			"-preset",
			"drawing",
			"-loop",
			"0",
			"-an",
			out,
		],
		{ encoding: "utf8" },
	);
	if (result.status !== 0) {
		throw new Error(`ffmpeg failed: ${result.stderr || result.error}`);
	}
}

function number(value, fallback, name) {
	if (value === undefined) return fallback;
	const parsed = Number(value);
	if (!Number.isFinite(parsed) || parsed <= 0) {
		throw new Error(`--${name} needs a positive number`);
	}
	return parsed;
}

export async function whatsNew({ flags, positional }) {
	const version = positional[0];
	if (!version || !VERSION.test(version)) {
		throw new Error("Usage: pnpm fe whats-new <version>, for example 1.2.0");
	}
	const options = {
		fps: number(flags.fps, DEFAULTS.fps, "fps"),
		quality: number(flags.quality, DEFAULTS.quality, "quality"),
		width: number(flags.width, DEFAULTS.width, "width"),
	};
	const browserPath = findBrowser();
	const ffmpeg = findFfmpeg();
	mkdirSync(workRoot, { recursive: true });
	const work = mkdtempSync(path.join(workRoot, "clips-"));
	const staging = path.join(work, "out");
	mkdirSync(staging);
	const { browser, close } = await launchBrowser(browserPath);
	let count = 1;
	try {
		for (let index = 1; index <= count; index += 1) {
			const frames = path.join(work, `frames-${index}`);
			mkdirSync(frames);
			const scene = await captureScene(browser, index, options, frames);
			count = scene.count;
			const out = path.join(staging, `${index}.webp`);
			encode(ffmpeg, frames, out, options);
			rmSync(frames, { recursive: true, force: true });
			const timeline = webpTimeline(readFileSync(out));
			if (!timeline.animated || timeline.totalMs !== scene.loop) {
				throw new Error(
					`${index}.webp plays ${timeline.totalMs} ms, expected the ${scene.loop} ms loop`,
				);
			}
		}
	} finally {
		await close();
	}
	const names = clipFiles(count);
	const sizes = names.map((name) => statSync(path.join(staging, name)).size);
	const problems = checkBudget(sizes);
	if (problems.length > 0) {
		rmSync(work, { recursive: true, force: true });
		throw new Error(`Over budget:\n  ${problems.join("\n  ")}`);
	}
	mkdirSync(mediaRoot, { recursive: true });
	for (const stale of staleVersionDirs(readdirSync(mediaRoot), version)) {
		rmSync(path.join(mediaRoot, stale), { recursive: true, force: true });
	}
	rmSync(path.join(mediaRoot, version), { recursive: true, force: true });
	renameSync(staging, path.join(mediaRoot, version));
	rmSync(work, { recursive: true, force: true });
	for (const [i, name] of names.entries()) {
		const timeline = webpTimeline(readFileSync(path.join(mediaRoot, version, name)));
		console.log(
			`  ${name}  ${(sizes[i] / 1000).toFixed(0).padStart(4)} KB  ${timeline.width}x${timeline.height}  ${timeline.delays.length} frames  ${timeline.totalMs} ms`,
		);
	}
	const total = sizes.reduce((sum, size) => sum + size, 0);
	console.log(
		`\u001b[32m✓ ${path.join("apps", "desktop-gpui", "assets", "whats-new", version)}: ${count} clips, ${(total / 1000).toFixed(0)} KB of ${BUDGET.total / 1000} KB\u001b[0m`,
	);
}

export const MAX_HIGHLIGHTS = 5;
const MAX_ZH_TITLE = 6;
const MAX_EN_WORDS = 3;
const MAX_ZH_LINE = 24;
const MAX_EN_LINE_WORDS = 12;
const HIGHLIGHT = /^-\s+\*\*(.+?)\*\*\s*[:：]\s*(.+)$/;

function highlightBlock(lines, heading) {
	const start = lines.findIndex((line) => line.trim() === heading);
	if (start === -1) return [];
	const rest = lines.slice(start + 1);
	const end = rest.findIndex((line) => line.startsWith("### "));
	return end === -1 ? rest : rest.slice(0, end);
}

export function parseHighlights(section) {
	const lines = section.replace(/\r\n/g, "\n").split("\n");
	const items = (block) =>
		block.flatMap((line) => {
			const match = HIGHLIGHT.exec(line.trim());
			return match ? [{ title: match[1].trim(), line: match[2].trim() }] : [];
		});
	const zh = highlightBlock(lines, "### 亮点");
	const en = highlightBlock(lines, "### Highlights");
	const headline = en.find(
		(line) => line.trim() !== "" && !line.trim().startsWith("- "),
	);
	return {
		zh: items(zh),
		en: items(en),
		headlineEn: headline ? headline.trim() : "",
	};
}

const MAX_ZH_SUMMARY = 30;
const HIGHLIGHT_HEADINGS = new Set(["### 亮点", "### Highlights"]);

export function checkReleaseNotes(section) {
	const lines = section.replace(/\r\n/g, "\n").split("\n");
	const problems = [];
	const summary = lines.find((line) => line.trim() !== "");
	if (summary && !summary.startsWith("#") && [...summary.trim()].length > MAX_ZH_SUMMARY) {
		problems.push(
			`The first line is over ${MAX_ZH_SUMMARY} characters: "${summary.trim()}"`,
		);
	}
	let inHighlights = false;
	for (const line of lines) {
		if (line.startsWith("### ")) inHighlights = HIGHLIGHT_HEADINGS.has(line.trim());
		if (inHighlights || !line.startsWith("- ")) continue;
		const item = line.slice(2).trim();
		if ([...item].length > MAX_ZH_LINE) {
			problems.push(`Over ${MAX_ZH_LINE} characters: "${item}"`);
		}
	}
	return problems;
}

export function checkReleaseMedia(section, version, dir = mediaRoot) {
	const { zh, en } = parseHighlights(section);
	if (zh.length === 0 && en.length === 0) return [];
	const problems = [];
	if (zh.length > MAX_HIGHLIGHTS || en.length > MAX_HIGHLIGHTS) {
		problems.push(`A version has at most ${MAX_HIGHLIGHTS} highlights`);
	}
	if (en.length > 0 && en.length !== zh.length) {
		problems.push(
			`### 亮点 (${zh.length}) and ### Highlights (${en.length}) need the same number of lines`,
		);
	}
	for (const { title, line } of [...zh, ...en]) {
		if (/[㐀-鿿]/.test(title)) {
			if ([...title].length > MAX_ZH_TITLE) {
				problems.push(
					`Highlight title "${title}" is over ${MAX_ZH_TITLE} characters`,
				);
			}
		} else if (title.split(/\s+/).length > MAX_EN_WORDS) {
			problems.push(
				`Highlight title "${title}" is over ${MAX_EN_WORDS} words`,
			);
		}
		if (/[㐀-鿿]/.test(line)) {
			if ([...line].length > MAX_ZH_LINE) {
				problems.push(
					`Highlight "${title}" line is over ${MAX_ZH_LINE} characters; see docs/copy-style.md`,
				);
			}
		} else if (line.split(/\s+/).length > MAX_EN_LINE_WORDS) {
			problems.push(
				`Highlight "${title}" line is over ${MAX_EN_LINE_WORDS} words; see docs/copy-style.md`,
			);
		}
	}
	const count = Math.min(Math.max(zh.length, en.length), MAX_HIGHLIGHTS);
	const folder = path.join(dir, version);
	const names = clipFiles(count);
	const sizes = [];
	for (const name of names) {
		const file = path.join(folder, name);
		if (!existsSync(file)) {
			problems.push(`${name} is missing from assets/whats-new/${version}`);
			sizes.push(0);
			continue;
		}
		const bytes = readFileSync(file);
		sizes.push(bytes.length);
		try {
			if (!webpTimeline(bytes).animated) {
				problems.push(`${name} is not animated`);
			}
		} catch {
			problems.push(`${name} is not a WebP file`);
		}
	}
	problems.push(...checkBudget(sizes));
	if (existsSync(folder)) {
		for (const name of readdirSync(folder)) {
			if (!names.includes(name)) {
				problems.push(`${name} in assets/whats-new/${version} has no highlight`);
			}
		}
	}
	if (existsSync(dir)) {
		for (const other of staleVersionDirs(readdirSync(dir), version)) {
			problems.push(
				`assets/whats-new/${other} must be deleted; only the newest version's media ships`,
			);
		}
	}
	return problems;
}
