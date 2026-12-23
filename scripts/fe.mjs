import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
	copyFileSync,
	existsSync,
	mkdirSync,
	readdirSync,
	readFileSync,
	renameSync,
	rmSync,
	statSync,
	watch,
	writeFileSync,
} from "node:fs";
import path from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath } from "node:url";
import {
	gpuiPlatformConfig,
	installedSetupSource,
	mainBinaryName,
} from "./bundle-gpui.mjs";
import { describe as describeFinding, privacyCheck } from "./privacy.mjs";
import { checkReleaseMedia, checkReleaseNotes, whatsNew } from "./whats-new.mjs";

export const root = path.resolve(
	path.dirname(fileURLToPath(import.meta.url)),
	"..",
);
export const gpuiDir = path.join(root, "apps", "desktop-gpui");
export const testdataDir = path.join(gpuiDir, "target", "testdata");
const testRecordingsDir = path.join(testdataDir, "storage", "Recordings");
export const distDir = path.join(root, "dist");
export const target = "x86_64-pc-windows-msvc";
export function setupTarget(platform = process.platform, arch = process.arch) {
	if (platform !== "darwin") return target;
	return `${arch === "arm64" ? "aarch64" : "x86_64"}-apple-darwin`;
}
const ffmpegBin = path.join(root, "target", "ffmpeg", "bin");
const HARMONYOS_SANS = {
	url: "https://alliance-communityfile-drcn.dbankcdn.com/FileServer/getFile/cmtyManage/011/111/111/0000000000011111111.20260627152129.89276966309836366526585265125586:50001231000000:2800:A0161E048334FE0271F9F5ECBBD5070D17381C7846125F4D7109DBC7B532C715.zip?needInitFileName=true",
	sha1: "22f5ba9f45fe6c70d4b6403a18bbd6620779a245",
	members: {
		"HarmonyOS_Sans_SC.ttf": "HarmonyOS Sans/HarmonyOS_Sans_SC.ttf",
		"LICENSE-HarmonyOS-Sans.txt": "HarmonyOS Sans/LICENSE-update.txt",
	},
};
export const chineseFontDir = path.join(
	gpuiDir,
	"assets",
	"fonts",
	"harmonyos-sans",
);
const isWindows = process.platform === "win32";

export const NSIS = {
	tauriCli: "2.11.2",
	url: "https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.11/nsis-3.11.zip",
	sha1: "ef7ff767e5cbd9edd22add3a32c9b8f4500bb10d",
	folder: "nsis-3.11",
	utilsUrl:
		"https://github.com/tauri-apps/nsis-tauri-utils/releases/download/nsis_tauri_utils-v0.5.3/nsis_tauri_utils.dll",
	utilsSha1: "75197fee3c6a814fe035788d1c34ead39349b860",
	utils: "Plugins/x86-unicode/additional/nsis_tauri_utils.dll",
	compiler: "Bin/makensis.exe",
	required: [
		"makensis.exe",
		"Bin/makensis.exe",
		"Stubs/lzma-x86-unicode",
		"Stubs/lzma_solid-x86-unicode",
		"Plugins/x86-unicode/additional/nsis_tauri_utils.dll",
		"Include/MUI2.nsh",
		"Include/FileFunc.nsh",
		"Include/x64.nsh",
		"Include/nsDialogs.nsh",
		"Include/WinMessages.nsh",
		"Include/Win/COM.nsh",
		"Include/Win/Propkey.nsh",
		"Include/Win/RestartManager.nsh",
	],
};

const COMMANDS = {
	setup:
		"Prepare a fresh machine: JS deps, FFmpeg/ONNX/DXC, patched gpui, HarmonyOS Sans font",
	dev: "Build and run the app (test data by default). --watch, --lang zh-CN|en, --real",
	check:
		"Compile-check the GPUI app, FrameEver Converter, the installer and the CLI, tests included",
	test: "Run GPUI tests (optional filter). --crate <package> runs one root-workspace crate's library tests instead (--ignored also runs ignored ones with output, --optimized builds it at opt-level 3). --installer runs only the installer's. --all adds converter, installer, encoder, export, utils, CLI and script tests",
	lint: "Cap leftovers, format check, clippy and translation tests",
	fmt: "Format the GPUI app and the root crates FrameEver changed",
	export:
		"Export the test recording: fe export h264|hevc|av1 [--project <.ever>]",
	converter:
		"Run FrameEver Converter against a fresh fake Cap-aniBullet 2.x install. --lang zh-CN|en",
	installer:
		"Run the installer window on test data (nothing is installed). --existing older|same|newer, --update, --uninstall, --lang zh-CN|en, --fallback",
	package:
		"Build the Windows installer and FrameEver Converter, or on macOS the disk image and updater archive, into dist/. --skip-sidecars, --version <x.y.z>",
	release: "Check, tag and push a release: fe release <x.y.z> [--skip-tests]",
	notes: "Print the CHANGELOG.md section for a version: fe notes <x.y.z>",
	manifest:
		"Write dist/latest.json from the signed packages in dist/: fe manifest --version <x.y.z> --repo <owner/name>",
	deps: "Show Rust dependency updates within version ranges and newer versions needing a manual bump. --apply updates both Cargo.lock files",
	doctor: "Check the environment and say how to fix anything missing",
	logs: "Print the app log tail: fe logs [--lines 200] [--grep <text>] [--real]",
	privacy:
		"Scan what you are about to push for private data (emails, local paths, keys). --staged, --all (every tracked file)",
	design: "Generate docs/design/tokens.css and tokens.js from tokens.json",
	icons:
		"Copy every icon in assets/icons/sources.json from its pinned Lucide or Tabler release",
	"whats-new":
		"Render the What's new clips for a version from docs/design/surfaces/whats-new-media.html into assets/whats-new/<version>/: fe whats-new <x.y.z> [--fps 20] [--quality 70] [--width 800]",
};

export function parseArgs(argv) {
	const flags = {};
	const positional = [];
	for (let index = 0; index < argv.length; index += 1) {
		const value = argv[index];
		if (!value.startsWith("--")) {
			positional.push(value);
			continue;
		}
		const [key, inline] = value.slice(2).split("=", 2);
		if (inline !== undefined) {
			flags[key] = inline;
		} else if (
			argv[index + 1] !== undefined &&
			!argv[index + 1].startsWith("--")
		) {
			flags[key] = argv[index + 1];
			index += 1;
		} else {
			flags[key] = true;
		}
	}
	return { flags, positional };
}

function pathKey(env) {
	return Object.keys(env).find((key) => key.toLowerCase() === "path") ?? "PATH";
}

const macDylibDirs = [
	path.join(root, "target", "native-deps", "lib"),
	path.join(root, "target", "Frameworks", "Spacedrive.framework", "Libraries"),
];

export function withFfmpeg(env = process.env, platform = process.platform) {
	const key = pathKey(env);
	const withPath = {
		...env,
		[key]: `${ffmpegBin}${path.delimiter}${env[key] ?? ""}`,
	};
	if (platform !== "darwin") return withPath;
	const fallback = [...macDylibDirs, env.DYLD_FALLBACK_LIBRARY_PATH]
		.filter(Boolean)
		.join(":");
	return { ...withPath, DYLD_FALLBACK_LIBRARY_PATH: fallback };
}

const DEV_APP_LOG = [
	"warn",
	"frameever_gpui=info",
	"frameever_recording=debug",
	"frameever_enc_ffmpeg=debug",
	"scap_direct3d=debug",
	"wgpu_core=error",
	"wgpu_hal=error",
].join(",");

export function testProfileEnv(env = process.env) {
	return {
		...withFfmpeg(env),
		FRAMEEVER_GPUI_APP_DATA_DIR: path.join(testdataDir, "appdata"),
		FRAMEEVER_GPUI_STORAGE_DIR: path.join(testdataDir, "storage"),
		FRAMEEVER_GPUI_LOG_DIR: path.join(testdataDir, "logs"),
		FRAMEEVER_AGENT_HOME: path.join(testdataDir, "agent-home"),
		RUST_LOG: env.RUST_LOG ?? DEV_APP_LOG,
	};
}

export function staleIncrementalDirs(dir, keep = 4) {
	if (!existsSync(dir)) return [];
	const byCrate = new Map();
	for (const name of readdirSync(dir)) {
		const full = path.join(dir, name);
		const crate = name.replace(/-[^-]+$/, "");
		const entries = byCrate.get(crate) ?? [];
		entries.push({ full, mtime: statSync(full).mtimeMs });
		byCrate.set(crate, entries);
	}
	return [...byCrate.values()].flatMap((entries) =>
		entries
			.sort((a, b) => b.mtime - a.mtime)
			.slice(keep)
			.map((entry) => entry.full),
	);
}

function pruneIncremental() {
	for (const workspace of [gpuiDir, root]) {
		for (const stale of staleIncrementalDirs(
			path.join(workspace, "target", "debug", "incremental"),
		)) {
			try {
				rmSync(stale, { recursive: true, force: true });
			} catch {}
		}
	}
}

function step(title) {
	console.log(`\n\u001b[36m▸ ${title}\u001b[0m`);
}

function fail(message) {
	console.error(`\n\u001b[31m✗ ${message}\u001b[0m`);
	process.exit(1);
}

function run(command, args, options = {}) {
	console.log(`\u001b[2m$ ${[command, ...args].join(" ")}\u001b[0m`);
	const result = spawnSync(command, args, {
		stdio: "inherit",
		cwd: options.cwd ?? root,
		env: options.env ?? process.env,
		shell: options.shell ?? false,
	});
	if (result.error) fail(`${command}: ${result.error.message}`);
	if (result.status !== 0 && !options.allowFailure) {
		fail(`${command} exited with ${result.status ?? result.signal}`);
	}
	return result.status ?? 1;
}

function capture(command, args, options = {}) {
	const result = spawnSync(command, args, {
		cwd: options.cwd ?? root,
		encoding: "utf8",
		shell: options.shell ?? false,
	});
	return result.status === 0 ? result.stdout.trim() : null;
}

function pnpm(args) {
	return isWindows ? ["cmd", ["/c", "pnpm", ...args]] : ["pnpm", args];
}

export function gitBash() {
	if (!isWindows) return "bash";
	const candidates = [];
	const git = capture("where", ["git"]);
	if (git) {
		for (const line of git.split(/\r?\n/)) {
			candidates.push(
				path.join(path.dirname(path.dirname(line.trim())), "bin", "bash.exe"),
			);
		}
	}
	candidates.push(
		"C:\\Program Files\\Git\\bin\\bash.exe",
		"D:\\Program Files\\Git\\bin\\bash.exe",
	);
	const found = candidates.find((candidate) => existsSync(candidate));
	if (!found) fail("Git Bash not found. Install Git for Windows.");
	return found;
}

function requireTool(command, args, name, hint) {
	const [program, programArgs] =
		command === "pnpm" ? pnpm(args) : [command, args];
	const version = capture(program, programArgs);
	if (!version) fail(`${name} is missing. ${hint}`);
	console.log(`  ${name}: ${version.split(/\r?\n/)[0]}`);
	return version;
}

function setup({ flags }) {
	step("Toolchain");
	const node = Number(process.versions.node.split(".")[0]);
	if (node < 20)
		fail(`Node ${process.versions.node} is too old; FrameEver needs Node 20+.`);
	console.log(`  node: ${process.versions.node}`);
	requireTool("pnpm", ["--version"], "pnpm", "Run: npm install -g pnpm@10.5.2");
	requireTool(
		"rustup",
		["--version"],
		"rustup",
		"Install Rust from https://rustup.rs",
	);
	requireTool(
		"cargo",
		["--version"],
		"cargo",
		"Install Rust from https://rustup.rs",
	);
	run("rustup", ["toolchain", "install", "stable", "--profile", "minimal"], {
		allowFailure: true,
	});

	if (
		!flags.ci &&
		(!existsSync(path.join(root, "node_modules")) || flags.install)
	) {
		step("JavaScript dependencies");
		run(...pnpm(["install", "--frozen-lockfile"]));
	}

	step(
		"Native dependencies (FFmpeg, ONNX Runtime, DXC) and .cargo/config.toml",
	);
	run(process.execPath, [path.join("scripts", "setup.js")], {
		env: { ...process.env, RUST_TARGET_TRIPLE: setupTarget() },
	});

	step("Patched gpui crates (../gpui-pre-patched)");
	run(gitBash(), [path.join("scripts", "prepare-gpui-dependency.sh")]);

	step(
		"HarmonyOS Sans (Chinese UI font, fetched from Huawei; its license forbids committing it)",
	);
	fetchChineseFont();

	if (isWindows) {
		step("NSIS installer compiler (Tauri's toolset, made large-address-aware)");
		prepareNsis();
	}

	if (!flags.ci) {
		step("Git hooks (privacy check before every push)");
		run("git", ["config", "core.hooksPath", HOOKS_DIR]);
	}
	const remotes = capture("git", ["remote"]) ?? "";
	if (remotes.split(/\r?\n/).includes("upstream")) {
		run("git", ["remote", "set-url", "--push", "upstream", UPSTREAM_PUSH_URL]);
		run("git", ["config", "remote.upstream.tagOpt", "--no-tags"]);
	}

	console.log("\n\u001b[32m✓ Ready. Next: pnpm fe dev\u001b[0m");
}

export function nsisToolsetDir(env = process.env) {
	const local =
		env.LOCALAPPDATA ?? path.join(env.USERPROFILE ?? "", "AppData", "Local");
	return path.join(local, "tauri", "NSIS");
}

export function missingNsisFiles(dir = nsisToolsetDir()) {
	return NSIS.required.filter((file) => !existsSync(path.join(dir, file)));
}

const PE_LARGE_ADDRESS_AWARE = 0x0020;

function peCharacteristicsOffset(image) {
	const header = image.readUInt32LE(0x3c);
	if (image.toString("latin1", header, header + 4) !== "PE\0\0") {
		throw new Error("not a PE image");
	}
	return header + 22;
}

export function isLargeAddressAware(image) {
	return (
		(image.readUInt16LE(peCharacteristicsOffset(image)) &
			PE_LARGE_ADDRESS_AWARE) !==
		0
	);
}

export function setLargeAddressAware(image) {
	const patched = Buffer.from(image);
	const offset = peCharacteristicsOffset(patched);
	patched.writeUInt16LE(
		patched.readUInt16LE(offset) | PE_LARGE_ADDRESS_AWARE,
		offset,
	);
	return patched;
}

function sha1(data) {
	return createHash("sha1").update(data).digest("hex");
}

function downloadVerified(url, expectedSha1, file) {
	mkdirSync(path.dirname(file), { recursive: true });
	if (!existsSync(file) || sha1(readFileSync(file)) !== expectedSha1) {
		run("curl", ["-fSL", "-o", file, url]);
	}
	const actual = sha1(readFileSync(file));
	if (actual !== expectedSha1) {
		rmSync(file, { force: true });
		fail(`${url} has SHA1 ${actual}, expected ${expectedSha1}`);
	}
	return file;
}

export function prepareNsis() {
	const dir = nsisToolsetDir();
	if (missingNsisFiles(dir).length > 0) {
		const cache = path.join(root, "target", "native-deps");
		const archive = downloadVerified(
			NSIS.url,
			NSIS.sha1,
			path.join(cache, `${NSIS.folder}.zip`),
		);
		const parent = path.dirname(dir);
		mkdirSync(parent, { recursive: true });
		rmSync(dir, { recursive: true, force: true });
		rmSync(path.join(parent, NSIS.folder), { recursive: true, force: true });
		run(systemTar(), ["-xf", archive, "-C", parent]);
		renameSync(path.join(parent, NSIS.folder), dir);
		const utils = downloadVerified(
			NSIS.utilsUrl,
			NSIS.utilsSha1,
			path.join(cache, "nsis_tauri_utils.dll"),
		);
		mkdirSync(path.dirname(path.join(dir, NSIS.utils)), { recursive: true });
		copyFileSync(utils, path.join(dir, NSIS.utils));
	}
	const still = missingNsisFiles(dir);
	if (still.length > 0)
		fail(`NSIS toolset at ${dir} is missing ${still.join(", ")}`);
	const compiler = path.join(dir, NSIS.compiler);
	const image = readFileSync(compiler);
	if (!isLargeAddressAware(image)) {
		writeFileSync(compiler, setLargeAddressAware(image));
	}
	if (!isLargeAddressAware(readFileSync(compiler)))
		fail(`Could not mark ${compiler} large-address-aware`);
	console.log(`  ${compiler}: large-address-aware`);
}

function systemTar() {
	return isWindows
		? path.join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe")
		: "tar";
}

export function missingChineseFont(dir = chineseFontDir) {
	return Object.keys(HARMONYOS_SANS.members).filter(
		(name) => !existsSync(path.join(dir, name)),
	);
}

function fetchChineseFont() {
	rmSync(path.join(gpuiDir, "assets", "fonts", "misans"), {
		recursive: true,
		force: true,
	});
	if (missingChineseFont().length === 0) {
		console.log("  Already present.");
		return;
	}
	const cache = downloadVerified(
		HARMONYOS_SANS.url,
		HARMONYOS_SANS.sha1,
		path.join(root, "target", "native-deps", "HarmonyOS-Sans.zip"),
	);
	const staging = path.join(
		root,
		"target",
		"native-deps",
		"harmonyos-sans-extract",
	);
	mkdirSync(staging, { recursive: true });
	run(systemTar(), [
		"-xf",
		cache,
		"-C",
		staging,
		...Object.values(HARMONYOS_SANS.members),
	]);
	mkdirSync(chineseFontDir, { recursive: true });
	for (const [name, member] of Object.entries(HARMONYOS_SANS.members)) {
		copyFileSync(path.join(staging, member), path.join(chineseFontDir, name));
	}
	const still = missingChineseFont();
	if (still.length > 0)
		fail(`HarmonyOS Sans files missing after extraction: ${still.join(", ")}`);
}

function writeTestLanguage(lang) {
	const appdata = path.join(testdataDir, "appdata");
	mkdirSync(appdata, { recursive: true });
	const storePath = path.join(appdata, "store");
	let store = {};
	try {
		store = JSON.parse(readFileSync(storePath, "utf8"));
	} catch {}
	store.general_settings = {
		...(store.general_settings ?? {}),
		language: lang,
	};
	writeFileSync(storePath, JSON.stringify(store, null, 2));
}

function cargoBuildDebug() {
	return (
		spawnSync("cargo", ["build"], { cwd: gpuiDir, stdio: "inherit" }).status ===
		0
	);
}

function appBinary() {
	return path.join(
		gpuiDir,
		"target",
		"debug",
		isWindows ? "frameever-gpui.exe" : "frameever-gpui",
	);
}

export const devPidFile = path.join(testdataDir, "fe-dev.pid");

export function runCopyPath(binary = appBinary()) {
	const extension = path.extname(binary);
	return path.join(
		path.dirname(binary),
		`${path.basename(binary, extension)}.fe-run${extension}`,
	);
}

function processCommand(pid) {
	const ps = spawnSync("ps", ["-ww", "-p", pid, "-o", "comm="], {
		encoding: "utf8",
	});
	return ps.stdout?.trim() ?? "";
}

export function previousDevAppStops(
	pidText,
	copy,
	windows,
	commandOf = processCommand,
) {
	const pid = pidText.trim();
	const known = /^\d+$/.test(pid);
	const image = path.basename(copy);
	if (!windows) {
		const isTestApp = known && path.basename(commandOf(pid)) === image;
		return isTestApp ? [["kill", [pid]]] : [];
	}
	const onlyTestApp = ["/FI", `IMAGENAME eq ${image}`];
	return [
		...(known ? [["taskkill", ["/F", "/T", ...onlyTestApp, "/PID", pid]]] : []),
		["taskkill", ["/F", "/IM", image]],
	];
}

function stopPreviousDevApp() {
	const pidText = existsSync(devPidFile)
		? readFileSync(devPidFile, "utf8")
		: "";
	for (const [command, args] of previousDevAppStops(
		pidText,
		runCopyPath(),
		isWindows,
	)) {
		spawnSync(command, args, { stdio: "ignore" });
	}
	rmSync(devPidFile, { force: true });
}

function copyForRun() {
	const copy = runCopyPath();
	for (let attempt = 0; attempt < 20; attempt += 1) {
		try {
			copyFileSync(appBinary(), copy);
			return copy;
		} catch (error) {
			if (attempt === 19) throw error;
			Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 250);
		}
	}
	return copy;
}

function launchApp(env) {
	const child = spawn(copyForRun(), [], {
		cwd: gpuiDir,
		env,
		stdio: "inherit",
	});
	child.on("error", (error) =>
		console.error(`frameever-gpui: ${error.message}`),
	);
	if (child.pid) {
		mkdirSync(testdataDir, { recursive: true });
		writeFileSync(devPidFile, String(child.pid));
	}
	return child;
}

export function converterAssetName(version) {
	return `FrameEver-Converter_${version}_x64.exe`;
}

export function converterEnv(dir, env = process.env) {
	return {
		...env,
		APPDATA: path.join(dir, "AppData", "Roaming"),
		FRAMEEVER_CONVERTER_VIDEOS_DIR: path.join(dir, "Videos"),
		FRAMEEVER_GPUI_APP_DATA_DIR: path.join(dir, "FrameEver"),
	};
}

export function writeFakeCapAniBullet2(dir) {
	const env = converterEnv(dir, {});
	const write = (file, content) => {
		mkdirSync(path.dirname(file), { recursive: true });
		writeFileSync(file, content);
	};
	write(
		path.join(env.APPDATA, "so.cap.desktop.anibullet", "store"),
		JSON.stringify({
			general_settings: { recordingQuality: "high", autoCompressInstant: true },
		}),
	);
	const base = path.join(env.FRAMEEVER_CONVERTER_VIDEOS_DIR, "Cap Recordings");
	write(
		path.join(base, "recordings", "Studio demo.cap", "recording-meta.json"),
		JSON.stringify({ pretty_name: "Studio demo", platform: "Windows" }),
	);
	write(path.join(base, "exports", "video", "Instant clip.mp4"), "original");
	write(
		path.join(base, "exports", "video", "Instant clip_compressed.mp4"),
		"compressed",
	);
	write(path.join(base, "exports", "screenshot", "Screenshot.png"), "png");
}

function converter({ flags }) {
	const dir = path.join(testdataDir, "converter");
	rmSync(dir, { recursive: true, force: true });
	writeFakeCapAniBullet2(dir);
	const env = converterEnv(dir);
	if (typeof flags.lang === "string") {
		const store = path.join(env.FRAMEEVER_GPUI_APP_DATA_DIR, "store");
		mkdirSync(path.dirname(store), { recursive: true });
		writeFileSync(
			store,
			JSON.stringify({ general_settings: { language: flags.lang } }),
		);
	}
	step("Build FrameEver Converter");
	run("cargo", ["build", "-p", "frameever-converter-app"], { cwd: gpuiDir });
	console.log(`  Fake Cap-aniBullet 2.x install and FrameEver data: ${dir}`);
	const exe = path.join(
		gpuiDir,
		"target",
		"debug",
		isWindows ? "frameever-converter.exe" : "frameever-converter",
	);
	run(exe, [], { env });
}

export const INSTALLER_APP = "frameever-installer-app";

export function installerPayloadEnv(nsis, installedBytes, env = process.env) {
	if (!existsSync(nsis)) throw new Error(`No NSIS installer at ${nsis}`);
	if (statSync(nsis).size === 0) throw new Error(`${nsis} is empty`);
	if (!(installedBytes > 0)) {
		throw new Error(`The installed size for ${path.basename(nsis)} is 0`);
	}
	return {
		...env,
		FRAMEEVER_INSTALLER_PAYLOAD: nsis,
		FRAMEEVER_INSTALLER_INSTALLED_BYTES: String(installedBytes),
	};
}

export function installerEnv(dir, existing, version, env = process.env) {
	const installed = {
		older: "0.9.0",
		same: version,
		newer: "9.9.9",
	}[existing];
	const app = path.join(dir, "Programs", "FrameEver");
	return {
		...env,
		LOCALAPPDATA: path.join(dir, "Local"),
		FRAMEEVER_GPUI_APP_DATA_DIR: path.join(dir, "FrameEver"),
		FRAMEEVER_INSTALLER_INSTALLED: installed ? `${app}|${installed}` : "none",
	};
}

function installer({ flags }) {
	const existing = typeof flags.existing === "string" ? flags.existing : null;
	if (existing && !["older", "same", "newer"].includes(existing)) {
		fail("--existing must be older, same or newer");
	}
	const dir = path.join(testdataDir, "installer");
	rmSync(dir, { recursive: true, force: true });
	const version = manifestVersion(
		path.join(gpuiDir, "installer", "Cargo.toml"),
	);
	const env = installerEnv(dir, existing, version);
	if (existing) {
		const app = env.FRAMEEVER_INSTALLER_INSTALLED.split("|")[0];
		mkdirSync(app, { recursive: true });
		writeFileSync(path.join(app, "FrameEver.exe"), "");
	}
	if (typeof flags.lang === "string") {
		const store = path.join(env.FRAMEEVER_GPUI_APP_DATA_DIR, "store");
		mkdirSync(path.dirname(store), { recursive: true });
		writeFileSync(
			store,
			JSON.stringify({ general_settings: { language: flags.lang } }),
		);
	}
	if (flags.fallback) env.FRAMEEVER_INSTALLER_FALLBACK = "1";
	step("Build the installer front end");
	run("cargo", ["build", "-p", INSTALLER_APP], { cwd: gpuiDir });
	console.log(`  Test data (no payload, nothing is installed): ${dir}`);
	const args = flags.update
		? ["--update"]
		: flags.uninstall
			? ["--uninstall"]
			: [];
	const exe = path.join(gpuiDir, "target", "debug", "frameever-setup.exe");
	run(exe, args, { env });
}

const WATCH_DIRS = [
	"apps/desktop-gpui/src",
	"apps/desktop-gpui/assets",
	"apps/desktop-gpui/kernels/src",
	...[
		"camera",
		"scap-targets",
		"recording",
		"timestamp",
		"utils",
		"project",
		"rendering",
		"editor",
		"export",
		"enc-ffmpeg",
	].map((crate) => `crates/${crate}/src`),
];

function dev({ flags }) {
	pruneIncremental();
	if (flags.lang && !["zh-CN", "en"].includes(flags.lang)) {
		fail("--lang takes zh-CN or en");
	}
	const isolated = !flags.real;
	if (isolated) {
		mkdirSync(testRecordingsDir, { recursive: true });
		if (flags.lang) writeTestLanguage(flags.lang);
	} else if (flags.lang) {
		fail(
			"--lang only applies to the test profile; change the language in Settings instead",
		);
	}
	const env = {
		...(isolated ? testProfileEnv() : withFfmpeg()),
		FRAMEEVER_GPUI_DEV_RESTORE: path.join(testdataDir, "dev-restore.json"),
	};
	console.log(
		isolated
			? `Test profile: ${testdataDir}`
			: "\u001b[33mUsing your real FrameEver data.\u001b[0m",
	);

	step("Build");
	if (!cargoBuildDebug()) fail("Build failed");
	stopPreviousDevApp();
	const exitWithApp = (child) =>
		child.on("exit", (code) => process.exit(code ?? 0));
	let app = launchApp(env);
	exitWithApp(app);
	if (!flags.watch) {
		process.on("SIGINT", () => app.kill());
		return;
	}

	console.log(
		"\u001b[36mWatching for changes. Close the app or press Ctrl+C to stop.\u001b[0m",
	);
	let timer = null;
	let building = false;
	let pending = false;
	const rebuild = () => {
		if (building) {
			pending = true;
			return;
		}
		building = true;
		step("Change detected: rebuilding");
		const ok = cargoBuildDebug();
		building = false;
		if (ok) {
			app.removeAllListeners("exit");
			app.kill();
			app = launchApp(env);
			exitWithApp(app);
			console.log("\u001b[32m✓ Relaunched\u001b[0m");
		} else {
			console.log(
				"\u001b[31m✗ Build failed; the running app was kept\u001b[0m",
			);
		}
		if (pending) {
			pending = false;
			rebuild();
		}
	};
	for (const dir of WATCH_DIRS) {
		const full = path.join(root, dir);
		if (!existsSync(full)) continue;
		watch(full, { recursive: true }, () => {
			clearTimeout(timer);
			timer = setTimeout(rebuild, 400);
		});
	}
	process.on("SIGINT", () => {
		app.kill();
		process.exit(0);
	});
}

function check() {
	pruneIncremental();
	step("GPUI app");
	run("cargo", ["check", "--tests"], { cwd: gpuiDir });
	step("FrameEver Converter");
	run("cargo", ["check", "-p", CONVERTER_APP, "--tests"], { cwd: gpuiDir });
	if (isWindows) {
		step("Installer front end");
		run("cargo", ["check", "-p", INSTALLER_APP, "--tests"], { cwd: gpuiDir });
	}
	step("CLI and converter core");
	run("cargo", [
		"check",
		"-p",
		"frameever",
		"-p",
		"frameever-converter",
		"--tests",
	]);
	console.log("\n\u001b[32m✓ Everything compiles\u001b[0m");
}

export function crateTestArgs(crate, filter, { ignored, optimized }) {
	if (typeof crate !== "string") {
		throw new Error("Usage: pnpm fe test [filter] --crate <package>");
	}
	return [
		"test",
		...(optimized
			? ["--config", `profile.dev.package.${crate}.opt-level=3`]
			: []),
		"-p",
		crate,
		...(crate === "frameever" ? ["--bin", "frameever"] : ["--lib"]),
		...filter,
		...(ignored ? ["--", "--ignored", "--nocapture"] : []),
	];
}

export function patchedGpuiPlatformCrate(platform = process.platform) {
	return platform === "win32" ? "gpui_windows" : "gpui_apple";
}

function patchedGpuiTests() {
	step("Patched gpui tests");
	const patchedCrates = path.join(root, "..", "gpui-pre-patched", "crates");
	const patchedCore = path.join(patchedCrates, "gpui").replaceAll("\\", "/");
	const platformCrate = patchedGpuiPlatformCrate();
	run(
		"cargo",
		[
			"test",
			"--lib",
			"--features",
			"test-support",
			"--target-dir",
			path.join(gpuiDir, "target", platformCrate.replace("_", "-")),
			"--config",
			`patch.crates-io.gpui-pre.path="${patchedCore}"`,
		],
		{ cwd: path.join(patchedCrates, platformCrate) },
	);
}

function test({ flags, positional }) {
	pruneIncremental();
	if (flags.installer) {
		step("Installer tests");
		run("cargo", ["test", "-p", INSTALLER_APP, "--", ...positional], {
			cwd: gpuiDir,
		});
		console.log("\n\u001b[32m✓ Tests passed\u001b[0m");
		return;
	}
	if (flags.crate !== undefined) {
		step(`${flags.crate} tests`);
		run("cargo", crateTestArgs(flags.crate, positional, flags), {
			env: withFfmpeg(),
		});
		console.log("\n\u001b[32m✓ Tests passed\u001b[0m");
		return;
	}
	step("GPUI tests");
	run("cargo", ["test", "--bin", "frameever-gpui", ...positional], {
		cwd: gpuiDir,
		env: withFfmpeg(),
	});
	if (flags.all) {
		step("Encoder, export, utils, converter and CLI tests");
		const oneVideoToolboxSessionAtATime =
			process.platform === "darwin" ? ["--", "--test-threads=1"] : [];
		run(
			"cargo",
			[
				"test",
				"-p",
				"frameever-enc-ffmpeg",
				"--lib",
				...oneVideoToolboxSessionAtATime,
			],
			{ env: withFfmpeg() },
		);
		run("cargo", ["test", "-p", "frameever-utils", "--lib"]);
		run("cargo", ["test", "-p", "frameever-project", "--lib"]);
		run("cargo", ["test", "-p", "frameever-converter"]);
		run("cargo", ["test", "-p", CONVERTER_APP], { cwd: gpuiDir });
		if (isWindows)
			run("cargo", ["test", "-p", INSTALLER_APP], { cwd: gpuiDir });
		run("cargo", ["test", "-p", "frameever-automation", "--lib"], {
			env: withFfmpeg(),
		});
		run("cargo", ["test", "-p", "frameever-export", "--lib"], {
			env: withFfmpeg(),
		});
		run("cargo", ["test", "-p", "frameever", "--bin", "frameever"], {
			env: withFfmpeg(),
		});
		run("cargo", ["test", "-p", "frameever", "--test", "cli"], {
			env: withFfmpeg(),
		});
		patchedGpuiTests();
		step("Packaging script tests");
		run(process.execPath, [
			"--test",
			"scripts/bundle-gpui.test.mjs",
			"scripts/cap-leftovers.test.mjs",
			"scripts/fe.test.mjs",
			"scripts/onnx-runtime.test.mjs",
			"scripts/prepare-gpui-dependency.test.mjs",
			"scripts/privacy.test.mjs",
			"scripts/repo-invariants.test.mjs",
			"scripts/whats-new.test.mjs",
		]);
	}
	console.log("\n\u001b[32m✓ Tests passed\u001b[0m");
}

const ROOT_CRATES = [
	"frameever",
	"frameever-automation",
	"frameever-export",
	"frameever-enc-ffmpeg",
	"frameever-utils",
	"frameever-converter",
	"frameever-cli-install",
];

const CONVERTER_APP = "frameever-converter-app";

function fmt() {
	run("cargo", ["fmt"], { cwd: gpuiDir });
	run("cargo", ["fmt", "-p", CONVERTER_APP], { cwd: gpuiDir });
	run("cargo", ["fmt", "-p", INSTALLER_APP], { cwd: gpuiDir });
	run("cargo", ["fmt", ...ROOT_CRATES.flatMap((crate) => ["-p", crate])]);
}

function lint() {
	pruneIncremental();
	step("Repo invariants");
	run(process.execPath, ["--test", "scripts/repo-invariants.test.mjs"]);
	step("Cap leftovers");
	run(process.execPath, ["scripts/cap-leftovers.mjs"]);
	step("Format");
	run("cargo", ["fmt", "--check"], { cwd: gpuiDir });
	run("cargo", ["fmt", "-p", CONVERTER_APP, "--check"], { cwd: gpuiDir });
	run("cargo", ["fmt", "-p", INSTALLER_APP, "--check"], { cwd: gpuiDir });
	step("Clippy");
	run("cargo", ["clippy", "--tests"], { cwd: gpuiDir });
	run("cargo", ["clippy", "-p", CONVERTER_APP, "--tests"], { cwd: gpuiDir });
	run("cargo", ["clippy", "-p", INSTALLER_APP, "--tests"], { cwd: gpuiDir });
	run("cargo", [
		"clippy",
		...ROOT_CRATES.flatMap((crate) => ["-p", crate]),
		"--tests",
	]);
	step("Translations");
	run("cargo", ["test", "--bin", "frameever-gpui", "i18n::"], {
		cwd: gpuiDir,
		env: withFfmpeg(),
	});
	run("cargo", ["test", "-p", CONVERTER_APP, "--test", "i18n"], {
		cwd: gpuiDir,
	});
	run("cargo", ["test", "-p", INSTALLER_APP, "--test", "i18n"], {
		cwd: gpuiDir,
	});
	console.log("\n\u001b[32m✓ Lint passed\u001b[0m");
}

export function firstRecording(dir) {
	if (!existsSync(dir)) return null;
	const bundles = readdirSync(dir, { withFileTypes: true })
		.filter((entry) => entry.isDirectory() && entry.name.endsWith(".ever"))
		.map((entry) => path.join(dir, entry.name))
		.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
	return bundles[0] ?? null;
}

function exportVideo({ flags, positional }) {
	const codec = positional[0] ?? "h264";
	if (!["h264", "hevc", "av1"].includes(codec))
		fail("Codec must be h264, hevc or av1");
	const project = flags.project ?? firstRecording(testRecordingsDir);
	if (!project) {
		fail(
			"No test recording yet. Run `pnpm fe dev`, record something, then try again.",
		);
	}
	const outDir = path.join(testdataDir, "exports");
	mkdirSync(outDir, { recursive: true });
	const output = path.join(
		outDir,
		`${path.basename(project, ".ever")}-${codec}.mp4`,
	);
	run(
		"cargo",
		[
			"run",
			"-q",
			"-p",
			"frameever",
			"--",
			"export",
			project,
			"-o",
			output,
			"--codec",
			codec,
		],
		{ env: withFfmpeg() },
	);
	const size = (statSync(output).size / 1024 / 1024).toFixed(1);
	console.log(`\n\u001b[32m✓ ${output} (${size} MB)\u001b[0m`);
}

const nativeDeps = {
	win32: [
		["target/ffmpeg/bin", ".dll"],
		["target/native-deps/dxc", ".dll"],
		["target/native-deps/onnxruntime/lib", ".dll"],
		["target/native-deps/vcruntime", ".dll"],
	],
	darwin: [
		["target/native-deps/Spacedrive.framework", ""],
		["target/native-deps/onnxruntime/lib", ".dylib"],
	],
};

export function missingNativeDeps(base = root, platform = "win32") {
	return nativeDeps[platform]
		.filter(([dir, extension]) => {
			const full = path.join(base, dir);
			return (
				!existsSync(full) ||
				!readdirSync(full).some((name) => name.endsWith(extension))
			);
		})
		.map(([dir]) => dir);
}

export const versionManifests = [
	path.join(gpuiDir, "Cargo.toml"),
	path.join(gpuiDir, "converter", "Cargo.toml"),
	path.join(gpuiDir, "installer", "Cargo.toml"),
	path.join(root, "apps", "cli", "Cargo.toml"),
];

export function stampVersion(version, manifests = versionManifests) {
	for (const manifest of manifests) {
		const text = readFileSync(manifest, "utf8");
		const next = text.replace(/^version = ".*"$/m, `version = "${version}"`);
		if (next === text && !text.includes(`version = "${version}"`)) {
			fail(`package.version not found in ${manifest}`);
		}
		writeFileSync(manifest, next);
	}
}

export const SEMVER = /^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/;

export function macAssetNames(version, triple) {
	const arch = triple.startsWith("aarch64") ? "aarch64" : "x64";
	const stem = `FrameEver_${version}_${arch}`;
	return { dmg: `${stem}.dmg`, archive: `${stem}.app.tar.gz` };
}

export function macBundleConfig(env) {
	const bundle = { createUpdaterArtifacts: false };
	if (!env.APPLE_SIGNING_IDENTITY) bundle.macOS = { signingIdentity: "-" };
	return { bundle };
}

function requireNativeDeps(platform) {
	const missing = [
		...missingNativeDeps(root, platform),
		...missingChineseFont(),
	];
	if (missing.length > 0) {
		fail(
			`Native dependencies are missing (${missing.join(", ")}). Run: pnpm fe setup`,
		);
	}
}

function stampRequestedVersion(flags) {
	if (typeof flags.version !== "string") return;
	if (!SEMVER.test(flags.version)) fail(`Not a version: ${flags.version}`);
	step(`Version ${flags.version}`);
	stampVersion(flags.version);
}

const megabytes = (file) => (statSync(file).size / 1024 / 1024).toFixed(1);

function packageMacApp({ flags }) {
	const triple = setupTarget();
	requireNativeDeps("darwin");
	stampRequestedVersion(flags);
	const started = Date.now();
	if (!flags["skip-sidecars"]) {
		step("Sidecars (frameever-muxer, frameever-cli)");
		run("bash", [path.join("scripts", "build-desktop-binaries.sh"), triple], {
			env: {
				...process.env,
				CARGO_PROFILE_RELEASE_DEBUG: "0",
				CARGO_PROFILE_RELEASE_STRIP: "symbols",
			},
		});
	}

	step("App and disk image");
	const bundleConfig = macBundleConfig(process.env);
	if (bundleConfig.bundle.macOS) {
		console.log(
			"  No APPLE_SIGNING_IDENTITY: signing ad hoc; Gatekeeper asks before the first launch.",
		);
	}
	const signing = Boolean(process.env.TAURI_SIGNING_PRIVATE_KEY);
	if (!signing) {
		console.log(
			"  No TAURI_SIGNING_PRIVATE_KEY: building without an updater archive.",
		);
	}
	const configFile = path.join(gpuiDir, "target", "fe-macos.conf.json");
	mkdirSync(path.dirname(configFile), { recursive: true });
	writeFileSync(configFile, JSON.stringify(bundleConfig));
	run(process.execPath, [
		path.join("scripts", "bundle-gpui.mjs"),
		triple,
		"--bundles",
		"app,dmg",
		"--config",
		configFile,
	]);

	const bundleDir = path.join(gpuiDir, "target", triple, "release", "bundle");
	const names = macAssetNames(
		manifestVersion(path.join(gpuiDir, "Cargo.toml")),
		triple,
	);
	mkdirSync(distDir, { recursive: true });
	const dmg = path.join(distDir, names.dmg);
	const archive = path.join(distDir, names.archive);
	for (const stale of [dmg, archive, `${archive}.sig`]) {
		rmSync(stale, { force: true });
	}
	const builtDmg = path.join(bundleDir, "dmg", names.dmg);
	if (!existsSync(builtDmg)) fail(`No disk image at ${builtDmg}`);
	copyFileSync(builtDmg, dmg);
	const minutes = ((Date.now() - started) / 60000).toFixed(1);
	console.log(
		`\n\u001b[32m✓ ${dmg} (${megabytes(dmg)} MB, ${minutes} min)\u001b[0m`,
	);
	if (!signing) return;
	step("Updater archive and signature");
	run(
		"tar",
		["-czf", archive, "-C", path.join(bundleDir, "macos"), "FrameEver.app"],
		{ env: { ...process.env, COPYFILE_DISABLE: "1" } },
	);
	run("pnpm", ["run", "tauri", "signer", "sign", archive], { cwd: gpuiDir });
	if (!existsSync(`${archive}.sig`)) fail(`No signature for ${archive}`);
	console.log(
		`\u001b[32m✓ ${archive} (${megabytes(archive)} MB) and its updater signature\u001b[0m`,
	);
}

function packageInstaller({ flags }) {
	if (process.platform === "darwin") return packageMacApp({ flags });
	if (!isWindows) fail("Packaging runs on Windows or macOS.");
	requireNativeDeps("win32");
	step("NSIS installer compiler");
	prepareNsis();
	stampRequestedVersion(flags);
	const started = Date.now();
	if (!flags["skip-sidecars"]) {
		step("Sidecars (frameever-muxer, frameever-cli)");
		run(
			gitBash(),
			[path.join("scripts", "build-desktop-binaries.sh"), target],
			{
				env: {
					...process.env,
					CARGO_PROFILE_RELEASE_DEBUG: "0",
					CARGO_PROFILE_RELEASE_STRIP: "symbols",
				},
			},
		);
	}

	step("Installer front end for the uninstall entry");
	const lean = { ...process.env };
	delete lean.FRAMEEVER_INSTALLER_PAYLOAD;
	delete lean.FRAMEEVER_INSTALLER_INSTALLED_BYTES;
	run(
		"cargo",
		["build", "--release", "-p", INSTALLER_APP, "--target", target],
		{ cwd: gpuiDir, env: lean },
	);
	const staged = path.join(gpuiDir, installedSetupSource);
	mkdirSync(path.dirname(staged), { recursive: true });
	copyFileSync(installerExe(target), staged);

	step("App and NSIS installer");
	const signing = Boolean(process.env.TAURI_SIGNING_PRIVATE_KEY);
	if (!signing) {
		console.log(
			"  No TAURI_SIGNING_PRIVATE_KEY: building an unsigned installer (no updater .sig).",
		);
	}
	const bundleArgs = ["--bundles", "nsis"];
	const unsigned = path.join(gpuiDir, "target", "fe-unsigned.conf.json");
	mkdirSync(path.dirname(unsigned), { recursive: true });
	writeFileSync(
		unsigned,
		JSON.stringify({ bundle: { createUpdaterArtifacts: false } }),
	);
	bundleArgs.push("--config", unsigned);
	run(
		process.execPath,
		[path.join("scripts", "bundle-gpui.mjs"), target, ...bundleArgs],
		{
			env: { ...process.env, CI: "false", RUST_TARGET_TRIPLE: target },
		},
	);

	const nsisDir = path.join(
		gpuiDir,
		"target",
		target,
		"release",
		"bundle",
		"nsis",
	);
	const installers = readdirSync(nsisDir).filter((name) =>
		name.endsWith("-setup.exe"),
	);
	if (installers.length === 0) fail(`No installer in ${nsisDir}`);
	const nsis = installers
		.map((name) => path.join(nsisDir, name))
		.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];

	step("Installer front end with NSIS inside");
	const installedBytes = installedPayloadFiles(target)
		.map((file) => statSync(file).size)
		.reduce((sum, size) => sum + size, 0);
	console.log(
		`  Installs ${(installedBytes / 1024 / 1024).toFixed(1)} MB from ${path.basename(nsis)}`,
	);
	let payloadEnv;
	try {
		payloadEnv = installerPayloadEnv(nsis, installedBytes);
	} catch (error) {
		fail(error.message);
	}
	run(
		"cargo",
		["build", "--release", "-p", INSTALLER_APP, "--target", target],
		{ cwd: gpuiDir, env: payloadEnv },
	);
	mkdirSync(distDir, { recursive: true });
	const newest = path.join(distDir, path.basename(nsis));
	for (const stale of [newest, `${newest}.sig`]) rmSync(stale, { force: true });
	copyFileSync(installerExe(target), newest);
	const copied = [newest];
	if (signing) {
		step("Updater signature");
		run("pnpm", ["run", "tauri", "signer", "sign", newest], {
			cwd: gpuiDir,
			shell: true,
		});
		if (!existsSync(`${newest}.sig`)) fail(`No signature for ${newest}`);
		copied.push(`${newest}.sig`);
	}

	step("FrameEver Converter");
	run(
		"cargo",
		["build", "--release", "-p", CONVERTER_APP, "--target", target],
		{ cwd: gpuiDir },
	);
	const converterExe = path.join(
		gpuiDir,
		"target",
		target,
		"release",
		"frameever-converter.exe",
	);
	const converterManifest = path.join(gpuiDir, "converter", "Cargo.toml");
	const converterAsset = path.join(
		distDir,
		converterAssetName(manifestVersion(converterManifest)),
	);
	copyFileSync(converterExe, converterAsset);

	const minutes = ((Date.now() - started) / 60000).toFixed(1);
	console.log(
		`\n\u001b[32m✓ ${path.join(distDir, path.basename(newest))} (${megabytes(newest)} MB, ${minutes} min)\u001b[0m`,
	);
	if (copied.length > 1) console.log("  Updater signature copied next to it.");
	console.log(
		`\u001b[32m✓ ${converterAsset} (${megabytes(converterAsset)} MB)\u001b[0m`,
	);
}

function installerExe(triple) {
	return path.join(gpuiDir, "target", triple, "release", "frameever-setup.exe");
}

export function expandResource(base, pattern) {
	const full = path.join(base, pattern);
	const name = path.basename(full);
	if (!name.includes("*")) return existsSync(full) ? [full] : [];
	const dir = path.dirname(full);
	if (!existsSync(dir)) return [];
	const escaped = name
		.replace(/[.+?^${}()|[\]\\]/g, "\\$&")
		.replace(/\*/g, ".*");
	const matcher = new RegExp(`^${escaped}$`, "i");
	return readdirSync(dir, { withFileTypes: true })
		.filter((entry) => entry.isFile() && matcher.test(entry.name))
		.map((entry) => path.join(dir, entry.name));
}

export function installedPayloadFiles(
	triple,
	base = gpuiDir,
	config = JSON.parse(
		readFileSync(path.join(gpuiDir, "tauri.conf.json"), "utf8"),
	),
) {
	const resources = {
		...config.bundle.resources,
		...gpuiPlatformConfig("win32").bundle.resources,
	};
	const files = [
		path.join(base, "target", triple, "release", mainBinaryName(triple)),
		...config.bundle.externalBin.map((binary) =>
			path.join(base, `${binary}-${triple}.exe`),
		),
		...Object.keys(resources).flatMap((pattern) =>
			expandResource(base, pattern),
		),
	];
	return [...new Set(files)].filter((file) => existsSync(file));
}

function manifestVersion(manifest) {
	const version = readFileSync(manifest, "utf8").match(
		/^version = "(.*)"$/m,
	)?.[1];
	if (!version) fail(`package.version not found in ${manifest}`);
	return version;
}

export function changelogSection(text, version) {
	const lines = text.replace(/\r\n/g, "\n").split("\n");
	const heading = (line) => line.startsWith("## ");
	const start = lines.findIndex(
		(line) =>
			heading(line) &&
			line.slice(3).trim().replace(/^\[/, "").startsWith(`${version}]`),
	);
	if (start === -1) return null;
	const rest = lines.slice(start + 1);
	const end = rest.findIndex(heading);
	const body = (end === -1 ? rest : rest.slice(0, end))
		.filter((line) => line.trim() !== "---")
		.join("\n")
		.trim();
	return body || null;
}

export const UNRELEASED = "未发布";

export function stampReleaseDate(text, version, date) {
	return text.replace(
		new RegExp(
			`^## \\[${version.replace(/\./g, "\\.")}\\] — ${UNRELEASED}[ \\t]*(\\r?)$`,
			"m",
		),
		`## [${version}] — ${date}$1`,
	);
}

function localDate() {
	const now = new Date();
	const pad = (value) => String(value).padStart(2, "0");
	return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

function releaseNotes(version) {
	const notes = changelogSection(
		readFileSync(path.join(root, "CHANGELOG.md"), "utf8"),
		version,
	);
	if (!notes)
		fail(
			`CHANGELOG.md has no "## [${version}] — <date>" section. Write it first.`,
		);
	const wordy = checkReleaseNotes(notes);
	if (wordy.length > 0)
		fail(
			`Release notes for ${version} are too long (docs/copy-style.md):\n  ${wordy.join("\n  ")}`,
		);
	const problems = checkReleaseMedia(notes, version);
	if (problems.length > 0)
		fail(
			`What's new media for ${version} is not ready:\n  ${problems.join("\n  ")}\nRun pnpm fe whats-new ${version}.`,
		);
	return notes;
}

export function parseCargoUpdate(output) {
	const lines = output.split(/\r?\n/).map((line) => line.trim());
	return {
		changes: lines.filter((line) =>
			/^(Updating|Adding|Removing|Downgrading) \S+ v/.test(line),
		),
		behind: lines.filter((line) =>
			/^Unchanged \S+ v\S+ \(available: v/.test(line),
		),
	};
}

function deps({ flags }) {
	const workspaces = [
		{ name: "Root workspace (CLI, sidecars, shared crates)", cwd: root },
		{ name: "GPUI app", cwd: gpuiDir },
	];
	for (const workspace of workspaces) {
		step(workspace.name);
		const args = flags.apply
			? ["update", "--verbose"]
			: ["update", "--dry-run", "--verbose"];
		const result = spawnSync("cargo", args, {
			cwd: workspace.cwd,
			encoding: "utf8",
		});
		if (result.status !== 0)
			fail(`cargo ${args.join(" ")} failed:\n${result.stderr}`);
		const { changes, behind } = parseCargoUpdate(
			`${result.stdout}\n${result.stderr}`,
		);
		console.log(
			`  ${changes.length} change(s) within version ranges${flags.apply ? ", applied" : ""}`,
		);
		console.log(
			`  ${behind.length} held back (newer major, pre-release pin or MSRV); bump these by hand:`,
		);
		for (const line of behind) console.log(`    ${line}`);
	}
	if (flags.apply) {
		console.log(
			"\n  Next: pnpm fe test --all, pnpm fe dev, pnpm fe export hevc, then commit both Cargo.lock files.",
		);
	} else {
		console.log("\n  Apply the in-range changes with: pnpm fe deps --apply");
	}
}

export function signatureKeyId(encoded) {
	const line = Buffer.from(encoded.trim(), "base64")
		.toString("utf8")
		.split(/\r?\n/)[1];
	const id = Buffer.from(line ?? "", "base64")
		.subarray(2, 10)
		.toString("hex");
	if (id.length !== 16) {
		throw new Error("Not a minisign key or signature");
	}
	return id;
}

const updatePlatforms = [
	["windows-x86_64", /-setup\.exe$/],
	["darwin-aarch64", /_aarch64\.app\.tar\.gz$/],
	["darwin-x86_64", /_x64\.app\.tar\.gz$/],
];

export function updateManifest({
	version,
	notes,
	pubDate,
	repo,
	publicKey,
	signatures,
}) {
	const trusted = signatureKeyId(publicKey);
	const platforms = {};
	for (const [name, text] of Object.entries(signatures)) {
		if (/\s/.test(name)) {
			throw new Error(
				`${name} contains spaces, which GitHub rewrites in asset URLs`,
			);
		}
		const platform = updatePlatforms.find(([, pattern]) =>
			pattern.test(name),
		)?.[0];
		if (!platform) throw new Error(`${name} belongs to no platform`);
		if (platforms[platform]) {
			throw new Error(`There are two packages for ${platform}`);
		}
		const signature = text.replace(/\s/g, "");
		if (!signature) throw new Error(`The signature of ${name} is empty`);
		const signed = signatureKeyId(signature);
		if (signed !== trusted) {
			throw new Error(
				`${name} was signed by key ${signed}, but the app trusts ${trusted}`,
			);
		}
		platforms[platform] = {
			url: `https://github.com/${repo}/releases/download/v${version}/${name}`,
			signature,
		};
	}
	if (Object.keys(platforms).length === 0) {
		throw new Error("No signed package to list");
	}
	return { version, notes, pub_date: pubDate, platforms };
}

function manifest({ flags }) {
	const { version, repo } = flags;
	if (
		typeof version !== "string" ||
		!SEMVER.test(version) ||
		typeof repo !== "string"
	) {
		fail("Usage: pnpm fe manifest --version <x.y.z> --repo <owner/name>");
	}
	const publicKey = process.env.FRAMEEVER_UPDATER_PUBKEY;
	if (!publicKey) fail("FRAMEEVER_UPDATER_PUBKEY is not set");
	const notesFile = path.join(distDir, "notes.md");
	if (!existsSync(notesFile) || statSync(notesFile).size === 0) {
		fail(`${notesFile} is missing; the build job reads it from CHANGELOG.md`);
	}
	const signatures = Object.fromEntries(
		readdirSync(distDir)
			.filter((name) => name.endsWith(".sig"))
			.map((name) => [
				name.slice(0, -".sig".length),
				readFileSync(path.join(distDir, name), "utf8"),
			]),
	);
	let latest;
	try {
		latest = updateManifest({
			version,
			notes: readFileSync(notesFile, "utf8"),
			pubDate: new Date().toISOString().replace(/\.\d+Z$/, "Z"),
			repo,
			publicKey,
			signatures,
		});
	} catch (error) {
		fail(error.message);
	}
	const text = `${JSON.stringify(latest, null, 2)}\n`;
	writeFileSync(path.join(distDir, "latest.json"), text);
	process.stdout.write(text);
}

function notes({ positional }) {
	const version = positional[0];
	if (!version || !SEMVER.test(version)) fail("Usage: pnpm fe notes <x.y.z>");
	process.stdout.write(`${releaseNotes(version)}\n`);
}

async function release({ flags, positional }) {
	const version = positional[0];
	if (!version || !SEMVER.test(version)) fail("Usage: pnpm fe release <x.y.z>");
	const tag = `v${version}`;
	step("Working tree");
	const dirty = capture("git", ["status", "--porcelain"]);
	if (dirty) fail(`Commit or stash your changes first:\n${dirty}`);
	if (capture("git", ["tag", "--list", tag]))
		fail(`Tag ${tag} already exists locally.`);
	const remote = capture("git", [
		"ls-remote",
		"--tags",
		"origin",
		`refs/tags/${tag}`,
	]);
	if (remote) fail(`Tag ${tag} already exists on origin.`);
	step("Release notes (CHANGELOG.md)");
	console.log(releaseNotes(version).replace(/^/gm, "  "));
	const head = capture("git", ["log", "-1", "--format=%h %s"]);
	const branch = capture("git", ["branch", "--show-current"]);
	console.log(`  ${branch} @ ${head}`);
	if (!flags["skip-tests"]) {
		test({ flags: { all: true }, positional: [] });
	}
	step("Confirm");
	const date = localDate();
	console.log(
		`  This dates the CHANGELOG.md entry ${date}, commits it, and pushes ${branch} and tag ${tag} to origin. The release workflow then builds, signs and publishes FrameEver ${version}.`,
	);
	const prompt = createInterface({
		input: process.stdin,
		output: process.stdout,
	});
	const answer = (await prompt.question(`  Release ${tag}? [y/N] `))
		.trim()
		.toLowerCase();
	prompt.close();
	if (answer !== "y" && answer !== "yes") {
		console.log("  Nothing changed.");
		return;
	}
	const changelog = path.join(root, "CHANGELOG.md");
	const text = readFileSync(changelog, "utf8");
	const stamped = stampReleaseDate(text, version, date);
	if (stamped !== text) {
		writeFileSync(changelog, stamped);
		run("git", ["add", "CHANGELOG.md"]);
		run("git", ["commit", "-m", `chore: 发布 ${version}`]);
	}
	run("git", ["tag", "-a", tag, "-m", `FrameEver ${version}`]);
	run("git", ["push", "origin", `HEAD:refs/heads/${branch}`]);
	run("git", ["push", "origin", tag]);
	const url = capture("git", ["remote", "get-url", "origin"]) ?? "";
	const slug = url.match(/github\.com[:/](.+?)(\.git)?$/)?.[1];
	console.log(`\n\u001b[32m✓ Pushed ${tag}\u001b[0m`);
	if (slug) console.log(`  Workflow: https://github.com/${slug}/actions`);
}

export function realLogsDir(env = process.env) {
	const local =
		env.LOCALAPPDATA ?? path.join(env.USERPROFILE ?? "", "AppData", "Local");
	return path.join(local, "io.github.anibullet.frameever", "logs");
}

export function latestLog(dir) {
	if (!existsSync(dir)) return null;
	const files = readdirSync(dir)
		.filter(
			(name) => name.startsWith("frameever.log") && !name.endsWith(".jsonl"),
		)
		.map((name) => path.join(dir, name))
		.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs);
	return files[0] ?? null;
}

function logs({ flags }) {
	const dir = flags.real ? realLogsDir() : path.join(testdataDir, "logs");
	const file = latestLog(dir);
	if (!file) fail(`No log in ${dir}. Run the app first (pnpm fe dev).`);
	const count = Number(flags.lines ?? 200);
	let lines = readFileSync(file, "utf8").split(/\r?\n/);
	if (typeof flags.grep === "string") {
		const needle = flags.grep.toLowerCase();
		lines = lines.filter((line) => line.toLowerCase().includes(needle));
	}
	console.log(`\u001b[2m${file}\u001b[0m`);
	console.log(lines.slice(-count).join("\n"));
}

function doctor() {
	const checks = [];
	const add = (name, ok, detail, fix) => checks.push({ name, ok, detail, fix });
	const version = (command, args) =>
		capture(command, args)?.split(/\r?\n/)[0] ?? null;

	const node = Number(process.versions.node.split(".")[0]);
	add(
		"Node 20+",
		node >= 20,
		process.versions.node,
		"Install Node 20 or newer",
	);
	const pnpmVersion = version(...pnpm(["--version"]));
	add("pnpm", Boolean(pnpmVersion), pnpmVersion, "npm install -g pnpm@10.5.2");
	add(
		"node_modules",
		existsSync(path.join(root, "node_modules")),
		"",
		"pnpm fe setup --install",
	);
	const toolchains = capture("rustup", ["toolchain", "list"]) ?? "";
	add(
		"Rust stable",
		toolchains.includes("stable"),
		"",
		"rustup toolchain install stable",
	);
	add(
		"Git Bash",
		(() => {
			try {
				return Boolean(gitBash());
			} catch {
				return false;
			}
		})(),
		"",
		"Install Git for Windows",
	);
	const missing = missingNativeDeps(
		root,
		process.platform === "darwin" ? "darwin" : "win32",
	);
	add(
		"FFmpeg / ONNX Runtime / DXC / Visual C++ runtime",
		missing.length === 0,
		missing.join(", "),
		"pnpm fe setup",
	);
	const cargoConfig = path.join(root, ".cargo", "config.toml");
	const config = existsSync(cargoConfig)
		? readFileSync(cargoConfig, "utf8")
		: "";
	add(
		".cargo/config.toml",
		config.includes("FFMPEG_DIR") && config.includes("LIBCLANG_PATH"),
		"",
		"pnpm fe setup",
	);
	const fonts = missingChineseFont();
	add(
		"HarmonyOS Sans font files",
		fonts.length === 0,
		fonts.join(", "),
		"pnpm fe setup",
	);
	add(
		"Patched gpui (../gpui-pre-patched)",
		existsSync(path.join(root, "..", "gpui-pre-patched", "crates", "gpui")),
		"",
		"pnpm fe setup",
	);
	add(
		"Privacy check before push",
		capture("git", ["config", "core.hooksPath"]) === HOOKS_DIR,
		"",
		"pnpm fe setup",
	);
	add(
		"Test recording (for fe export)",
		Boolean(firstRecording(testRecordingsDir)),
		"",
		"pnpm fe dev, then record something",
	);
	const upstreamProblems = upstreamGuardProblems(
		capture("git", ["remote", "-v"]) ?? "",
		capture("git", ["config", "--get", "remote.upstream.tagOpt"]),
	);
	add(
		"Upstream CapSoftware/Cap is read-only",
		upstreamProblems.length === 0,
		upstreamProblems.join("; "),
		"pnpm fe setup",
	);

	for (const check of checks) {
		const mark = check.ok ? "\u001b[32m✓\u001b[0m" : "\u001b[31m✗\u001b[0m";
		const detail = check.detail ? ` \u001b[2m${check.detail}\u001b[0m` : "";
		console.log(
			`${mark} ${check.name}${detail}${check.ok ? "" : `  → ${check.fix}`}`,
		);
	}
	const broken = checks.filter(
		(check) => !check.ok && check.name !== "Test recording (for fe export)",
	);
	if (broken.length > 0) process.exit(1);
}

export const HOOKS_DIR = ".githooks";

export const UPSTREAM_PUSH_URL = "DISABLED-upstream-is-read-only";

export function upstreamGuardProblems(remoteVerbose, tagOpt) {
	const upstream = [];
	for (const line of remoteVerbose.split(/\r?\n/)) {
		const match = line.trim().match(/^upstream\s+(\S+)\s+\((fetch|push)\)$/);
		if (match) upstream.push({ url: match[1], kind: match[2] });
	}
	if (upstream.length === 0) return [];
	const problems = [];
	const push = upstream.find((row) => row.kind === "push");
	if (!push || push.url !== UPSTREAM_PUSH_URL) {
		problems.push(
			`upstream push URL must be ${UPSTREAM_PUSH_URL} so a push cannot reach CapSoftware/Cap (run pnpm fe setup)`,
		);
	}
	if (tagOpt !== "--no-tags") {
		problems.push(
			"remote.upstream.tagOpt must be --no-tags so an upstream v* tag is not fetched and later pushed to origin, which starts a release",
		);
	}
	return problems;
}

export function pushRemoteProblem(remoteName, remoteUrl) {
	const name =
		remoteName === true || remoteName == null ? "" : String(remoteName);
	const url = remoteUrl == null ? "" : String(remoteUrl);
	if (name === "" && url === "") return null;
	if (name === "upstream" || /CapSoftware\/Cap/i.test(url)) {
		return `refusing to push to ${name || url}: CapSoftware/Cap is read-only`;
	}
	return null;
}

function readStdin() {
	try {
		return readFileSync(0, "utf8");
	} catch {
		return "";
	}
}

function privacy({ flags, positional }) {
	if (flags.hook) {
		const problem = pushRemoteProblem(flags.hook, positional?.[0]);
		if (problem) fail(problem);
	}
	const mode = flags.hook
		? "hook"
		: flags.staged
			? "staged"
			: flags.all
				? "tree"
				: "outgoing";
	const { scope, findings } = privacyCheck({
		mode,
		stdin: mode === "hook" ? readStdin() : "",
	});
	step(`Privacy check: ${scope}`);
	if (findings.length === 0) {
		console.log("\u001b[32m✓ No private data found\u001b[0m");
		return;
	}
	for (const finding of findings) console.log(`  ${describeFinding(finding)}`);
	fail(
		`${findings.length} possible leak(s). Remove them (rewrite the commit if it is already committed), or, if a match is public on purpose, add it to scripts/privacy-allow.json.`,
	);
}

export const designDir = path.join(root, "docs", "design");

export function easeMove({ zeta, omega }, steps = 40) {
	const damped = omega * Math.sqrt(1 - zeta * zeta);
	const at = (t) =>
		1 -
		Math.exp(-zeta * omega * t) *
			(Math.cos(damped * t) + ((zeta * omega) / damped) * Math.sin(damped * t));
	return Array.from({ length: steps + 1 }, (_, index) =>
		index === steps ? 1 : Number(at(index / steps).toFixed(4)),
	);
}

function oklch([lightness, chroma, hue, alpha]) {
	return `oklch(${lightness} ${chroma} ${hue}${alpha === undefined ? "" : ` / ${alpha}`})`;
}

function cssName(name) {
	return `--${name.replaceAll("_", "-")}`;
}

function brandVars(brand) {
	const vars = [];
	for (const [family, steps] of Object.entries(brand)) {
		for (const [step, value] of Object.entries(steps)) {
			const name = Array.isArray(steps)
				? `${family}-${Number(step) + 1}`
				: family === "fixed"
					? step
					: `${family}-${step}`;
			vars.push([`--${name}`, oklch(value)]);
		}
	}
	return vars;
}

function tokenRef(ref, theme, tokens) {
	if (!ref.includes(".")) {
		const known = [...tokens.semantic, ...tokens.componentVars].some(
			(token) => token.name === ref,
		);
		if (!known) throw new Error(`Unknown design token: ${ref}`);
		return `var(${cssName(ref)})`;
	}
	const [family, step] = ref.split(".");
	const steps = tokens.brand[theme][family];
	const value = Array.isArray(steps) ? steps[Number(step) - 1] : steps?.[step];
	if (!value) throw new Error(`Unknown design token: ${ref}`);
	if (family === "fixed") return `var(--${step})`;
	return `var(--${family}-${step})`;
}

function themeVars(theme, tokens) {
	return [
		...brandVars(tokens.brand[theme]),
		...[...tokens.semantic, ...tokens.componentVars]
			.map((token) => [
				cssName(token.name),
				tokenRef(token[theme], theme, tokens),
			])
			.filter(([name, value]) => value !== `var(${name})`),
	];
}

function sharedVars(tokens) {
	const { motion } = tokens;
	return [
		...tokens.type.scale.flatMap((step) => [
			[`--text-${step.name}`, `${step.size}px`],
			[`--line-${step.name}`, `${step.line}px`],
		]),
		...Object.entries(tokens.space).map(([name, value]) => [
			`--space-${name}`,
			`${value}px`,
		]),
		...Object.entries(tokens.radius).map(([name, value]) => [
			`--radius-${name}`,
			`${value}px`,
		]),
		...Object.entries(tokens.size).map(([name, value]) => [
			`--${name}`,
			name === "icon-stroke" ? `${value}` : `${value}px`,
		]),
		...Object.entries(motion.duration).map(([name, value]) => [
			`--duration-${name}`,
			`${value}ms`,
		]),
		...Object.entries(motion.ease).map(([name, value]) => [
			`--ease-${name}`,
			value,
		]),
		["--ease-move", `linear(${easeMove(motion.move).join(", ")})`],
	];
}

function cssRule(selector, vars) {
	return `${selector} {\n${vars.map(([name, value]) => `\t${name}: ${value};`).join("\n")}\n}\n`;
}

export function designCss(tokens) {
	return [
		cssRule(":root", [
			["color-scheme", "dark"],
			...themeVars("dark", tokens),
			...sharedVars(tokens),
		]),
		cssRule('[data-theme="light"]', [
			["color-scheme", "light"],
			...themeVars("light", tokens),
		]),
	].join("\n");
}

export function designJs(tokens) {
	return `window.FRAMEEVER_TOKENS = ${JSON.stringify(tokens)};\n`;
}

function design() {
	const tokens = JSON.parse(
		readFileSync(path.join(designDir, "tokens.json"), "utf8"),
	);
	writeFileSync(path.join(designDir, "tokens.css"), designCss(tokens));
	writeFileSync(path.join(designDir, "tokens.js"), designJs(tokens));
	console.log(
		`\u001b[32m✓ ${path.join("docs", "design")}: tokens.css, tokens.js\u001b[0m`,
	);
}

export function iconTarball({ package: name, version }) {
	return `https://registry.npmjs.org/${name}/-/${name.split("/").pop()}-${version}.tgz`;
}

export function vendoredIcon(
	svg,
	{ package: name, version, license },
	stroke,
	{ filled = false } = {},
) {
	if (!svg.includes('stroke-width="2"'))
		throw new Error("Expected a 2 px stroke icon");
	const stroked = svg.replace('stroke-width="2"', `stroke-width="${stroke}"`);
	const icon = filled
		? stroked.replace('fill="none"', 'fill="currentColor"')
		: stroked;
	return icon.startsWith("<!--")
		? icon
		: `<!-- @license ${name} v${version} - ${license} -->\n${icon}`;
}

export function iconFiles({ lucide, lucideFilled, tabler }) {
	return [
		...lucide.map((file) => ({
			file,
			release: "lucide",
			source: file,
			filled: false,
		})),
		...Object.entries(lucideFilled).map(([file, source]) => ({
			file,
			release: "lucide",
			source,
			filled: true,
		})),
		...tabler.map((file) => ({
			file,
			release: "tabler",
			source: file,
			filled: false,
		})),
	];
}

function icons() {
	const dir = path.join(gpuiDir, "assets", "icons");
	const manifest = JSON.parse(
		readFileSync(path.join(dir, "sources.json"), "utf8"),
	);
	const tokens = JSON.parse(
		readFileSync(path.join(designDir, "tokens.json"), "utf8"),
	);
	const cache = path.join(root, "target", "native-deps", "icons");
	const unpacked = {};
	for (const [key, release] of Object.entries(manifest.releases)) {
		const archive = downloadVerified(
			iconTarball(release),
			release.sha1,
			path.join(cache, `${key}-${release.version}.tgz`),
		);
		const folder = path.join(cache, `${key}-${release.version}`);
		rmSync(folder, { recursive: true, force: true });
		mkdirSync(folder, { recursive: true });
		run(systemTar(), [
			"-xf",
			archive,
			"-C",
			folder,
			`package/${release.folder}`,
		]);
		unpacked[key] = path.join(folder, "package", release.folder);
	}
	const vendored = iconFiles(manifest);
	const kept = new Set([
		...vendored.map(({ file }) => file),
		...manifest.custom,
	]);
	for (const name of readdirSync(dir)) {
		if (name.endsWith(".svg") && !kept.has(name.slice(0, -".svg".length)))
			rmSync(path.join(dir, name));
	}
	for (const { file, release, source, filled } of vendored) {
		const svg = readFileSync(
			path.join(unpacked[release], `${source}.svg`),
			"utf8",
		);
		writeFileSync(
			path.join(dir, `${file}.svg`),
			vendoredIcon(
				svg,
				manifest.releases[release],
				tokens.size["icon-stroke"],
				{ filled },
			),
		);
	}
	console.log(
		`\u001b[32m✓ ${path.join("assets", "icons")}: ${vendored.length} icons\u001b[0m`,
	);
}

function help() {
	console.log("Usage: pnpm fe <command> [options]\n");
	for (const [name, description] of Object.entries(COMMANDS)) {
		console.log(`  ${name.padEnd(10)} ${description}`);
	}
}

const HANDLERS = {
	setup,
	dev,
	check,
	test,
	lint,
	fmt,
	export: exportVideo,
	converter,
	installer,
	package: packageInstaller,
	release,
	notes,
	manifest,
	deps,
	doctor,
	logs,
	privacy,
	design,
	icons,
	"whats-new": async (args) => {
		try {
			await whatsNew(args);
		} catch (error) {
			fail(error.message);
		}
	},
};

if (
	process.argv[1] &&
	path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
	const [name, ...rest] = process.argv.slice(2);
	const handler = HANDLERS[name];
	if (!handler) {
		help();
		process.exit(name && name !== "help" ? 1 : 0);
	}
	await handler(parseArgs(rest));
}
