const { L, icon, shell, onChange } = FE;
const fill = (id, html) => {
	document.getElementById(id).innerHTML = html;
};
const appArt = {
	terminal:
		'<rect width="20" height="20" rx="4.5" fill="#23272e"/><path d="M5 6.5 8.5 10 5 13.500M10.500 13.500h4.500" fill="none" stroke="#7ee0a3" stroke-width="1.600" stroke-linecap="round" stroke-linejoin="round"/>',
	browser:
		'<rect width="20" height="20" rx="4.500" fill="#f4f6fa"/><circle cx="10" cy="10" r="6.200" fill="#2f8cf0"/><path d="m13 7-1.900 4.100L7 13l1.900-4.100z" fill="#fff"/>',
	notes:
		'<rect width="20" height="20" rx="4.500" fill="#fdfcf6"/><path d="M0 4.500A4.500 4.500 0 0 1 4.500 0h11A4.500 4.500 0 0 1 20 4.500V6H0z" fill="#f6c02f"/><path d="M4.500 10h11M4.500 13.500h7" stroke="#b9b5a6" stroke-width="1.400" stroke-linecap="round"/>',
};
const app = (name, size) =>
	`<svg width="${size}" height="${size}" viewBox="0 0 20 20" aria-hidden="true" style="flex:none">${appArt[name]}</svg>`;
const picture = (path) => `<img alt="" src="../../../apps/desktop-gpui/assets/backgrounds/${path}-thumbnail.jpg">`;
const wave = (coloured) =>
	`<div class="co-wave ${coloured ? "on" : ""}">${[22, 40, 64, 48, 82, 100, 70, 46, 60, 88, 54, 34, 66, 92, 58, 38, 24]
		.map((height) => `<i style="height:${height}%"></i>`)
		.join("")}</div>`;
const target = (mark, label, on) => `<div class="co-target ${on ? "on" : ""}">${mark}<span>${label}</span></div>`;
const row = (name, label, value) =>
	`<div class="co-row">${icon(name)}<span>${label}</span><em>${value}${icon("chevron-down", "sm")}</em></div>`;
const tile = (art, name, meta, source) =>
	`<div><div class="co-thumb">${art}</div><div class="co-name">${name}</div><div class="co-meta">${source ? app(source, 14) : ""}${meta}</div></div>`;

const column = (next) => `
	<div class="co-win"><div class="co-targets">
		${target(icon("monitor", "lg"), L("Display", "显示器"))}
		${target(icon("app-window", "lg"), L("Window", "窗口"))}
		${target(icon("scan", "lg"), L("Area", "区域"))}</div>
		${row("mic", L("Microphone", "麦克风"), L("Default", "默认"))}
		${row("volume-2", L("System audio", "系统声音"), next ? L("Window sound", "窗口声音") : L("App only", "仅程序"))}</div>
	<div class="co-win"><div class="co-tiles">
		${tile(picture("cities/santorini"), L("Product demo", "产品演示"), "02:14", next && "browser")}
		${tile(picture("cities/nyc"), L("Bug report", "问题复现"), "00:38", next && "terminal")}
		${tile(picture("cities/rome"), L("Meeting notes", "会议纪要"), "12:40", next && "notes")}
		${tile(wave(next), L("Voice note", "口述备忘"), "05:02")}</div></div>`;

const references = [
	["Screen Studio audio", "https://screen.studio/guide/recording-system-audio", "The sound choice sits with system audio, before recording", "声音范围和系统声音放在一起，录制前选"],
	["getDisplayMedia", "https://developer.mozilla.org/en-US/docs/Web/API/MediaDevices/getDisplayMedia", "windowAudio (window or system) is set before a window is picked", "先定只录窗口还是全部声音，再选窗口"],
	["Raycast", "https://www.raycast.com", "Grey interface; colour is the real app icon and the copied swatch", "界面是灰的，颜色来自真实的程序图标和复制的色块"],
	["Screen Studio", "https://screen.studio", "Grey toolbars; colour sits in the timeline, the picture and one accent", "工具栏是灰的，颜色在时间轴、画面和一个强调色上"],
	["Linear 2026", "https://linear.app/now/behind-the-latest-design-refresh", "Removed coloured icon backgrounds, muted the sidebar", "去掉彩色图标底块，侧栏调暗"],
	["Apple HIG", "https://developer.apple.com/design/human-interface-guidelines/sidebars", "Coloured sidebar icons need a clear purpose and stay rare", "侧栏图标上色要有明确用途，并且少用"],
	["Atlassian", "https://atlassian.design/foundations/color/data-visualization-color", "Remove colour that communicates nothing", "不传达信息的颜色应该去掉"],
];

const render = () => {
	fill("t-compare", L("Colour from real content", "颜色来自真实内容"));
	fill("l-compare", L("The interface stays neutral; the things you record bring the colour.", "界面保持中性，颜色由你录的东西带进来。"));
	fill(
		"grid",
		[
			[false, "Now", "现在"],
			[true, "Proposed", "建议"],
		]
			.map(([next, en, zh]) => `<div class="co-col"><h3>${L(en, zh)}</h3>${column(next)}</div>`)
			.join(""),
	);
	fill("t-references", L("References", "参考"));
	fill(
		"reference-table",
		references
			.map(([name, href, en, zh]) => `<tr><td><a href="${href}" target="_blank" rel="noreferrer">${name}</a></td><td>${L(en, zh)}</td></tr>`)
			.join(""),
	);
};

shell({
	here: "color-options",
	depth: 1,
	sections: [
		["compare", "Compare", "对比"],
		["references", "References", "参考"],
	],
});
render();
onChange(render);
