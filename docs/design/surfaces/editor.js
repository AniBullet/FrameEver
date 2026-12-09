const { L, icon, pick, shell, onChange } = FE;

Object.assign(window.FRAMEEVER_ICONS, {
	redo: '<path d="M21 7v6h-6"/><path d="M3 17a9 9 0 0 1 9-9 9 9 0 0 1 6 2.3l3 2.7"/>',
	crop: '<path d="M6 2v14a2 2 0 0 0 2 2h14"/><path d="M18 22V8a2 2 0 0 0-2-2H2"/>',
	proportions:
		'<rect width="20" height="16" x="2" y="4" rx="2"/><path d="M12 9v11"/><path d="M2 9h13a2 2 0 0 1 2 2v9"/>',
	"skip-back":
		'<polygon points="19 20 9 12 19 4 19 20"/><line x1="5" x2="5" y1="19" y2="5"/>',
	"skip-forward":
		'<polygon points="5 4 15 12 5 20 5 4"/><line x1="19" x2="19" y1="5" y2="19"/>',
	"zoom-in":
		'<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/><path d="M11 8v6M8 11h6"/>',
	"zoom-out":
		'<circle cx="11" cy="11" r="8"/><path d="m21 21-4.3-4.3"/><path d="M8 11h6"/>',
	"mouse-pointer-2": '<path d="m4 4 7.07 17 2.51-7.39L21 11.07z"/>',
	captions:
		'<rect width="18" height="14" x="3" y="5" rx="2" ry="2"/><path d="M7 15h4M15 15h2M7 11h2M13 11h4"/>',
	box: '<path d="M21 8a2 2 0 0 0-1-1.73l-7-4a2 2 0 0 0-2 0l-7 4A2 2 0 0 0 3 8v8a2 2 0 0 0 1 1.73l7 4a2 2 0 0 0 2 0l7-4A2 2 0 0 0 21 16Z"/><path d="m3.3 7 8.7 5 8.7-5"/><path d="M12 22V12"/>',
	layers:
		'<path d="m12 2 10 5-10 5L2 7z"/><path d="m2 12 10 5 10-5"/><path d="m2 17 10 5 10-5"/>',
	music:
		'<path d="M9 18V5l12-2v13"/><circle cx="6" cy="18" r="3"/><circle cx="18" cy="16" r="3"/>',
	mask: '<rect width="18" height="18" x="3" y="3" rx="2" stroke-dasharray="3 3"/>',
	bookmark: '<path d="m19 21-7-4-7 4V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16z"/>',
	move: '<path d="M12 2v20"/><path d="m15 19-3 3-3-3"/><path d="m19 9 3 3-3 3"/><path d="M2 12h20"/><path d="m5 9-3 3 3 3"/><path d="m9 5 3-3 3 3"/>',
});

const glyphs = {
	minimize: '<svg viewBox="0 0 10 10"><path d="M0 5.5h10"/></svg>',
	maximize:
		'<svg viewBox="0 0 10 10"><rect x="0.5" y="0.5" width="9" height="9" rx="1"/></svg>',
	close: '<svg viewBox="0 0 10 10"><path d="m0.5 0.5 9 9m0-9-9 9"/></svg>',
};
const scene =
	'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180" preserveAspectRatio="xMidYMid slice" aria-hidden="true"><rect width="320" height="180" fill="#F2F1EC"/><rect width="60" height="180" fill="#D9D6CB"/><rect x="72" y="16" width="120" height="10" rx="2" fill="#2B3A55"/><rect x="72" y="36" width="210" height="6" rx="2" fill="#A9A79C"/><rect x="72" y="50" width="180" height="6" rx="2" fill="#A9A79C"/><rect x="72" y="72" width="104" height="72" rx="4" fill="#E2725B"/><rect x="186" y="72" width="104" height="72" rx="4" fill="#3E7CB1"/><rect x="10" y="20" width="40" height="6" rx="2" fill="#2B3A55"/><rect x="10" y="36" width="32" height="6" rx="2" fill="#A9A79C"/><rect x="10" y="52" width="36" height="6" rx="2" fill="#A9A79C"/></svg>';

const TOTAL = 222;
const fmt = (s) =>
	`${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

const sl = (k, en, zh, min, max, val, unit = "", step = 1) => ({
	t: "sl",
	k,
	en,
	zh,
	min,
	max,
	val,
	unit,
	step,
});
const tg = (k, en, zh, val = false) => ({ t: "tg", k, en, zh, val });
const se = (k, en, zh, opts, val = 0) => ({ t: "se", k, en, zh, opts, val });
const sg = (k, opts, val = 0) => ({ t: "sg", k, opts, val });
const sw = (en, zh, color) => ({ t: "sw", en, zh, color });
const nt = (en, zh) => ({ t: "nt", en, zh });
const bt = (en, zh, act) => ({ t: "bt", en, zh, act });
const pd = (k, en, zh, val = 5) => ({ t: "pd", k, en, zh, val });
const ti = (k, opts, val = 0, four = false) => ({
	t: "ti",
	k,
	opts,
	val,
	four,
});
const gr = (en, zh, rows, opt = {}) => ({ en, zh, rows, ...opt });
const st = (k, en, zh, val, step, min, max, unit = "") => ({
	t: "st",
	k,
	en,
	zh,
	val,
	step,
	min,
	max,
	unit,
});
const O = (...pairs) => pairs;
const positions = O(
	["Top left", "左上"],
	["Top centre", "上中"],
	["Top right", "右上"],
	["Bottom left", "左下"],
	["Bottom centre", "下中"],
	["Bottom right", "右下"],
);
const fonts = O(
	["System sans-serif", "系统无衬线"],
	["System serif", "系统衬线"],
	["System monospace", "系统等宽"],
);
const weights = O(["Normal", "常规"], ["Medium", "中等"], ["Bold", "粗体"]);
const corners = O(["Squircle", "超椭圆"], ["Rounded", "圆角"]);
const grades = O(
	["None", "无"],
	["Cinematic", "电影"],
	["Noir", "黑白"],
	["Vintage", "复古"],
	["Frost", "霜冷"],
	["Golden", "金色"],
	["Midnight", "午夜"],
	["Vivid", "鲜艳"],
	["Dreamy", "梦幻"],
);
const colour = (p) =>
	gr(
		"Color correction",
		"调色",
		[
			ti(`${p}grade`, grades),
			sl(`${p}grain`, "Grain", "颗粒", 0, 100, 0),
			...(p === "s"
				? [tg("gradeCursor", "Apply to cursor", "应用到光标")]
				: []),
		],
		{
			shut: true,
			sub: gr(
				"Fine-tune colors",
				"微调颜色",
				[
					sl(`${p}str`, "Strength", "强度", 0, 100, 100),
					sl(`${p}exp`, "Exposure", "曝光", -100, 100, 0),
					sl(`${p}con`, "Contrast", "对比度", -100, 100, 0),
					sl(`${p}sat`, "Saturation", "饱和度", -100, 100, 0),
					sl(`${p}tmp`, "Temperature", "色温", -100, 100, 0),
					sl(`${p}tnt`, "Tint", "色调", -100, 100, 0),
					sl(`${p}spl`, "Split tone", "分离色调", -100, 100, 0),
					sl(`${p}fad`, "Fade", "褪色", 0, 100, 0),
					sl(`${p}vig`, "Vignette", "暗角", 0, 100, 0),
				],
				{ shut: true },
			),
		},
	);

const bgBodies = {
	desktop: [bt("Import desktop background", "导入桌面背景")],
	wallpaper: [
		sg(
			"wtheme",
			O(
				["macOS", "macOS"],
				["Dark", "深色"],
				["Blue", "蓝色"],
				["Cities", "城市"],
				["Purple", "紫色"],
				["Orange", "橙色"],
			),
		),
		{ t: "swatches", n: 9 },
	],
	image: [
		bt("Choose or drop an image", "选择或拖入图片"),
		nt("JPG, PNG, GIF, WebP, BMP", "JPG、PNG、GIF、WebP、BMP"),
	],
	color: [
		sw("Color", "颜色", "#FFFFFF"),
		{ t: "swatches", n: 17, solid: true },
	],
	gradient: [
		{ t: "swatches", n: 18, grad: true },
		sw("From", "起始色", "#4785FF"),
		sw("To", "结束色", "#FF4766"),
		sl("gAngle", "Angle", "角度", 0, 360, 90, "°"),
		sl("gNoise", "Noise", "噪点", 0, 100, 0),
		sl("gGrain", "Grain scale", "颗粒大小", 1, 100, 3),
		bt("Randomize", "随机"),
	],
	animated: [
		{ t: "swatches", n: 12, grad: true },
		sl("aMotion", "Motion", "运动", 0, 100, 40),
		{ t: "stops" },
		bt("Randomize", "随机"),
		bt("Save as template", "保存为模板"),
		gr(
			"Fine-tune",
			"微调",
			[
				sg(
					"aTab",
					O(
						["Flow", "流动"],
						["Lighting", "光照"],
						["Texture", "质感"],
						["Colour", "色彩"],
					),
				),
				sl("aDir", "Direction", "方向", 0, 360, 45, "°"),
				sl("aScale", "Flow scale", "流动尺度", 0.5, 5, 2, "", 0.1),
				sl("aStr", "Flow strength", "流动强度", 0, 100, 50),
				sl("aCurve", "Curvature", "曲率", 0, 100, 50),
				sl("aDet", "Detail", "细节", 1, 6, 3),
			],
			{ shut: true },
		),
	],
};

const SPEEDS = ["0.5x", "0.75x", "1x", "1.25x", "1.5x", "1.75x", "2x", "3x"];
const TRANSITIONS = O(
	["Cross dissolve", "交叉溶解"],
	["Dip to black", "黑场过渡"],
	["Dip to white", "白场过渡"],
	["Push left", "向左推入"],
	["Push right", "向右推入"],
	["Push up", "向上推入"],
	["Push down", "向下推入"],
	["Wipe left", "向左擦除"],
	["Wipe right", "向右擦除"],
	["Wipe up", "向上擦除"],
	["Wipe down", "向下擦除"],
	["Zoom", "缩放"],
);
const SHAPES = O(
	["Arrow", "箭头", "arrow-up-right"],
	["Line", "直线", "slash"],
	["Rectangle", "矩形", "square"],
	["Ellipse", "椭圆", "circle"],
	["Highlight", "高亮", "highlighter"],
	["Step", "步骤", "hash"],
);
const SP_KINDS = {
	text: ["text", "文字"],
	mask: ["masks", "遮罩"],
	captions: ["captions", "字幕"],
	style: ["styles", "样式"],
	shape: ["shapes", "形状"],
};
const FILLERS = O(
	["Hesitations", "迟疑音"],
	["Filler phrases", "口头禅"],
	["Repeated words", "重复词"],
	["False starts", "改口"],
);
const PAUSES = [
	{ at: 19, len: 2.4 },
	{ at: 49.6, len: 1.8 },
	{ at: 95, len: 1.2 },
];
const EQ_PRESETS = O(
	["Off", "关闭"],
	["Natural", "自然"],
	["Clear", "清晰"],
	["Warm", "温暖"],
	["Bright", "明亮"],
	["Broadcast", "广播"],
);
const EQ_BANDS = O(
	["Low cut", "低切"],
	["Low", "低频"],
	["Low-mid", "中低频"],
	["High-mid", "中高频"],
	["High", "高频"],
);
const EQ_CURVES = [
	[80, 0, 0, 0, 0],
	[70, 1, -1, 1.5, 1],
	[90, -1, -2.5, 3, 2],
	[60, 3, 1, -1, -2],
	[80, -1, -1, 2.5, 4.5],
	[80, 4, -3, 3, 2],
];
const EQ_HZ = [80, 120, 400, 3000, 9000];
const txBuild = (paragraphs) => {
	const words = [];
	paragraphs.forEach(([at, text], p) => {
		text.split(" ").forEach((raw, n) => {
			const mark = "~^=-".includes(raw[0]) ? raw[0] : "";
			words.push({
				p,
				at: at + n * 0.8,
				text: raw.slice(mark.length).replace("_", " "),
				kind: mark ? "~^=".indexOf(mark) : -1,
				cut: mark === "-",
			});
		});
	});
	return words;
};
const TX = {
	en: txBuild([
		[
			4,
			"So ~um today I want to show you the new library. It keeps every recording you make in one place.",
		],
		[
			30,
			"Now open the library and ^you_know pick the =the recording from this morning. ~Uh you can rename it, or drag it straight into another app.",
		],
		[
			52,
			"-That -is -it. Export when you are ready and the file stays on this PC.",
		],
	]),
	zh: txBuild([
		[
			4,
			"那么 ~嗯 今天 给你 看看 新的 资源库。 它把 你录的 每一段 都放在 一个地方。",
		],
		[
			30,
			"现在 打开 资源库， ^那个 选中 今天 =今天 早上的 录制。 ~呃 你可以 给它 重命名， 也可以 直接 拖到 别的 应用里。",
		],
		[52, "-就这样。 准备好了 就导出， 文件 留在 这台 电脑上。"],
	]),
};

const TABS = {
	background: { icon: "image", en: "Background", zh: "背景" },
	screen: { icon: "monitor", en: "Screen", zh: "画面" },
	camera: { icon: "webcam", en: "Camera", zh: "摄像头" },
	audio: { icon: "volume-2", en: "Audio", zh: "音频" },
	cursor: { icon: "mouse-pointer-2", en: "Cursor", zh: "光标" },
	keyboard: { icon: "keyboard", en: "Keyboard", zh: "按键" },
	captions: { icon: "captions", en: "Captions", zh: "字幕" },

	overlays: { icon: "layers", en: "Overlays", zh: "叠加" },
	scenes: { icon: "box", en: "Scenes", zh: "场景" },
};
const groups = {
	screen: () => [
		gr("Frame", "窗口外框", [
			ti(
				"frame",
				O(
					["None", "无"],
					["macOS", "macOS"],
					["Windows", "Windows"],
					["Browser", "浏览器"],
					["MacBook", "MacBook"],
				),
			),
			sg("frameTheme", O(["Light", "浅色"], ["Dark", "深色"])),
			{ t: "input", en: "URL", zh: "网址", ph: "frameever.app" },
		]),
		gr("Layout", "布局", [
			sl("padding", "Padding", "内边距", 0, 40, 10, "%"),
			se(
				"padStyle",
				"Padding style",
				"内边距样式",
				O(["Proportional", "按比例"], ["Even", "四边等宽"]),
			),
			sl("rounding", "Rounded corners", "圆角", 0, 100, 8, "%"),
			se("corner", "Corner style", "圆角样式", corners),
			sl("motion", "Motion blur", "运动模糊", 0, 100, 100, "%"),
		]),
		gr("Shadow", "阴影", [sl("shadow", "Shadow", "阴影", 0, 100, 74)], {
			sub: gr(
				"Advanced shadow settings",
				"高级阴影设置",
				[
					sl("shS", "Size", "大小", 0, 100, 14),
					sl("shO", "Opacity", "不透明度", 0, 100, 68),
					sl("shB", "Blur", "模糊", 0, 100, 4),
				],
				{ shut: true },
			),
		}),
		gr(
			"Border",
			"描边",
			[
				tg("border", "Show border", "显示描边"),
				{
					when: "border",
					rows: [
						sl("bW", "Width", "宽度", 1, 20, 5),
						sw("Color", "颜色", "#000000"),
						sl("bO", "Opacity", "不透明度", 0, 100, 50),
					],
				},
			],
			{ shut: true },
		),
		gr(
			"MacBook notch",
			"MacBook 刘海",
			[
				tg("notch", "Show notch", "显示刘海"),
				{
					when: "notch",
					rows: [
						sl("nW", "Width", "宽度", 0, 40, 18),
						sl("nH", "Height", "高度", 0, 15, 4),
						sl("nP", "Position", "位置", 0, 100, 50),
					],
				},
			],
			{ shut: true },
		),
		colour("s"),
	],
	camera: () => [
		gr("Placement", "位置", [
			pd("camPos", "Position", "位置"),
			tg("camHide", "Hide camera", "隐藏摄像头"),
			tg("camMirror", "Mirror camera", "镜像摄像头"),
			se(
				"camBg",
				"Background",
				"背景",
				O(
					["Off", "关闭"],
					["Light blur", "轻度模糊"],
					["Heavy blur", "重度模糊"],
				),
			),
			se(
				"camShape",
				"Shape",
				"形状",
				O(["Square", "方形"], ["Source", "原始比例"]),
			),
		]),
		gr("Size", "大小", [
			sl("camSize", "Size", "大小", 20, 80, 30, "%"),
			sl("camZoom", "Size during zoom", "缩放时的大小", 10, 60, 60, "%"),
			tg("camKeep", "Keep original size during zoom", "缩放时保持原大小"),
		]),
		gr(
			"Corners and shadow",
			"圆角和阴影",
			[
				sl("camR", "Rounded corners", "圆角", 0, 100, 100, "%"),
				se("camC", "Corner style", "圆角样式", corners),
				sl("camS", "Shadow", "阴影", 0, 100, 63),
			],
			{
				sub: gr(
					"Advanced shadow settings",
					"高级阴影设置",
					[
						sl("cS", "Size", "大小", 0, 100, 34),
						sl("cO", "Opacity", "不透明度", 0, 100, 44),
						sl("cB", "Blur", "模糊", 0, 100, 11),
					],
					{ shut: true },
				),
			},
		),
		colour("c"),
	],
	audio: () => [
		gr("Audio", "音频", [
			tg("mute", "Mute audio", "静音"),
			se(
				"stereo",
				"Microphone stereo mode",
				"麦克风立体声",
				O(["Stereo", "立体声"], ["Mono L", "左声道"], ["Mono R", "右声道"]),
			),
			sl("mic", "Microphone volume", "麦克风音量", -30, 10, 0, " dB", 0.1),
			sl("sys", "System audio volume", "系统音频音量", -30, 10, 0, " dB", 0.1),
		]),
		gr("Studio Sound", "录音棚音质", [
			tg("sound", "Studio Sound", "录音棚音质"),
			{
				when: "sound",
				rows: [
					sg(
						"soundLevel",
						O(["Light", "轻度"], ["Balanced", "均衡"], ["Strong", "强力"]),
						1,
					),
					nt(
						"Removes room echo and background noise.",
						"去除房间回声和背景噪声。",
					),
					tg("soundNew", "Use for new recordings", "用于新录制"),
				],
			},
		]),
		gr("Voice EQ", "人声 EQ", [{ t: "eq" }]),
		gr(
			"Sync",
			"同步",
			[
				{ t: "sync", en: "System audio", zh: "系统音频" },
				{ t: "sync", en: "Microphone", zh: "麦克风" },
				{ t: "sync", en: "Camera", zh: "摄像头" },
			],
			{ shut: true },
		),
	],
	cursor: () => [
		gr("Cursor", "光标", [
			tg("cursor", "Show cursor", "显示光标", true),
			{
				when: "cursor",
				rows: [
					ti(
						"curStyle",
						O(
							["Default", "默认"],
							["Windows", "Windows"],
							["macOS", "macOS"],
							["macOS Tahoe", "macOS Tahoe"],
							["Circle", "圆形"],
						),
					),
					sl("curSize", "Size", "大小", 20, 300, 100, "%"),
					sl("curTilt", "Tilt", "倾斜", 0, 100, 15, "%"),
					tg("curSvg", "High quality SVG cursors", "高清 SVG 光标", true),
				],
			},
		]),
		gr(
			"Movement",
			"移动",
			[
				ti(
					"curMove",
					O(
						["Slow", "缓慢"],
						["Smooth", "顺滑"],
						["Mellow", "柔和"],
						["Fast", "迅速"],
					),
					2,
					true,
				),
				tg("curHover", "Follow hover highlights", "跟随悬停高亮", true),
				tg("curSmooth", "Smooth movement", "平滑移动", true),
				{
					when: "curSmooth",
					rows: [
						sl("tens", "Tension", "张力", 1, 600, 470),
						sl("fric", "Friction", "摩擦", 0, 200, 70),
						sl("mass", "Mass", "质量", 0.1, 15, 3, "", 0.1),
					],
				},
			],
			{ shut: true },
		),
		gr(
			"Click ripple",
			"点击波纹",
			[
				tg("ripple", "Click ripple", "点击波纹"),
				{
					when: "ripple",
					rows: [
						sw("Color", "颜色", "#4785FF"),
						sl("rS", "Strength", "强度", 0, 100, 70, "%"),
						sl("rZ", "Size", "大小", 25, 300, 100, "%"),
						sl("rD", "Duration", "时长", 0.2, 1.5, 0.6, " s", 0.05),
					],
				},
			],
			{ shut: true },
		),
		gr(
			"Click sounds",
			"点击声音",
			[
				tg("clkSnd", "Click sounds", "点击声音"),
				{
					when: "clkSnd",
					rows: [
						sg("clkType", O(["Mouse", "鼠标"], ["Trackpad", "触控板"])),
						sl("clkV", "Volume", "音量", 0, 100, 60, "%"),
					],
				},
			],
			{ shut: true },
		),
		gr(
			"Hide when idle",
			"空闲时隐藏",
			[
				tg("idle", "Hide when idle", "空闲时隐藏"),
				{
					when: "idle",
					rows: [
						sl("idleD", "Inactivity delay", "空闲延迟", 0.5, 5, 2, " s", 0.1),
					],
				},
			],
			{ shut: true },
		),
	],
	keyboard: () => [
		gr("Keyboard", "按键", [
			tg("keys", "Show keyboard", "显示按键"),
			tg("kTyping", "Show typing", "显示打字", true),
			bt("Generate keyboard segments", "生成按键片段"),
		]),
		gr("Key style", "按键样式", [
			ti(
				"kStyle",
				O(
					["Classic", "经典"],
					["macOS", "macOS"],
					["Windows", "Windows"],
					["Mechanical", "机械"],
				),
				2,
				true,
			),
			sg(
				"kTheme",
				O(["Light", "浅色"], ["Dark", "深色"], ["Retro", "复古"]),
				1,
			),
		]),
		gr("Type keys", "打字按键", [
			{ t: "input", en: "Keys", zh: "按键", ph: "Hello world" },
			sg(
				"kSplit",
				O(["Words", "按词"], ["Keys", "按键"], ["Sentence", "按句"]),
			),
			nt(
				"Adds hand-made key presses at the playhead. Typed text appears letter by letter.",
				"在播放头处加入手动的按键。输入的文字会逐个字母出现。",
			),
			bt("Add keys at playhead", "在播放头处添加按键"),
		]),
		gr("Key sounds", "按键声音", [
			tg("kSnd", "Key sounds", "按键声音"),
			{
				when: "kSnd",
				rows: [
					ti(
						"kPack",
						O(
							["Mechanical", "机械"],
							["Deep", "低沉"],
							["Laptop", "笔记本"],
							["Typewriter", "打字机"],
						),
						0,
						true,
					),
					sl("kSndV", "Volume", "音量", 0, 100, 60, "%"),
				],
			},
		]),
		gr("Style", "样式", [
			se("kFont", "Font family", "字体", fonts),
			sl("kSize", "Size", "大小", 12, 100, 50),
			se("kWeight", "Font weight", "字重", weights),
			sw("Text color", "文字颜色", "#FFFFFF"),
			sw("Background color", "背景颜色", "#000000"),
			sl("kBg", "Background opacity", "背景不透明度", 0, 100, 95, "%"),
			se("kPos", "Position", "位置", positions, 4),
		]),
		gr(
			"Timing",
			"时间",
			[
				sl("kFade", "Fade duration", "淡入淡出时长", 0, 50, 15),
				sl("kLinger", "Linger duration", "停留时长", 0, 300, 80),
				sl(
					"kGroup",
					"Grouping threshold",
					"合并阈值",
					50,
					1000,
					500,
					" ms",
					10,
				),
			],
			{ shut: true },
		),
		gr(
			"What's shown",
			"显示内容",
			[
				tg("kMod", "Show modifiers", "显示修饰键", true),
				tg("kSpec", "Show special keys", "显示特殊键", true),
				tg("kUp", "Uppercase", "大写"),
			],
			{ shut: true },
		),
	],
	captions: () => [
		gr("Transcription", "转写", [
			...(S.tx.empty || S.shown.has("captions")
				? []
				: [bt("Show captions", "显示字幕", ["toggle-track", "captions"])]),
			se(
				"model",
				"Model",
				"模型",
				O(
					["Recommended · ~870MB", "推荐 · ~870MB"],
					["High accuracy · ~2.4GB", "高精度 · ~2.4GB"],
					["Small · 466MB", "小 · 466MB"],
					["Medium · 1.5GB", "中 · 1.5GB"],
				),
			),
			se(
				"lang",
				"Language",
				"语言",
				O(
					["Auto detect", "自动检测"],
					["English", "English"],
					["Chinese", "中文"],
				),
			),
			bt("Regenerate captions", "重新生成字幕"),
			tg("capFill", "Show filler words", "显示语气词"),
			{ t: "link", en: "Delete model", zh: "删除模型" },
		]),
		gr("Style", "样式", [
			{ t: "sp", kind: "captions" },
			ti(
				"capPreset",
				O(
					["Classic", "经典"],
					["Karaoke", "卡拉 OK"],
					["Highlight", "高亮"],
					["Pop", "跳动"],
					["Minimal", "极简"],
					[
						"Soft",
						"柔和",
						null,
						[
							"Rounded charcoal card with a soft shadow.",
							"圆角炭灰色卡片，带柔和阴影。",
						],
					],
				),
				5,
			),
			se("capFont", "Font family", "字体", fonts),
			sl("capSize", "Size", "大小", 12, 100, 24),
			se("capWeight", "Font weight", "字重", weights, 2),
			tg("capUp", "Uppercase", "大写"),
			sw("Text color", "文字颜色", "#FFFFFF"),
			sw("Background color", "背景颜色", "#000000"),
			sl("capBg", "Background opacity", "背景不透明度", 0, 100, 90, "%"),
		]),
		gr(
			"Active word",
			"当前词",
			[
				tg("capWord", "Active word highlight", "当前词高亮"),
				{
					when: "capWord",
					rows: [
						se(
							"capHl",
							"Highlight style",
							"高亮样式",
							O(["Color", "颜色"], ["Pill", "胶囊"]),
						),
						sw("Highlight color", "高亮颜色", "#FFD400"),
					],
				},
			],
			{ shut: true },
		),
		gr(
			"Position and motion",
			"位置和动画",
			[
				se("capPos", "Position", "位置", [["Manual", "手动"], ...positions], 5),
				{
					whenIs: ["capPos", 0, 5],
					rows: [
						sl("capX", "Horizontal position", "水平位置", 0, 100, 50, "%", 0.1),
						sl("capY", "Vertical position", "垂直位置", 0, 100, 85, "%", 0.1),
						bt("Reset position", "重置位置"),
					],
				},
				se(
					"capAnim",
					"Animation style",
					"动画样式",
					O(["None", "无"], ["Bounce", "弹跳"], ["Pop", "弹出"]),
					1,
				),
				sl("capFade", "Fade duration", "淡入淡出时长", 0, 50, 15),
			],
			{ shut: true },
		),
	],
};
groups.background = () => [
	gr("Source", "来源", [
		sg(
			"bgKind",
			O(
				["Desktop", "桌面"],
				["Wallpaper", "壁纸"],
				["Image", "图片"],
				["Color", "纯色"],
				["Gradient", "渐变"],
				["Animated", "动态"],
			),
			4,
		),
		{ t: "bgbody" },
	]),
	gr("Blur", "模糊", [sl("bgBlur", "Background blur", "背景模糊", 0, 100, 0)]),
];

const audioBase = groups.audio;
groups.audio = () =>
	vtOn()
		? [
				gr("Clip track", "片段轨", [
					tg("vtMuteM", "Mute", "静音"),
					sl("vtVolM", "Volume", "音量", 0, 200, 100, "%"),
				]),
				...S.vt.tracks.map((_, k) =>
					vtAudioGroup(k, `Video ${k + 1}`, `视频 ${k + 1}`),
				),
				...audioBase(),
			]
		: audioBase();

const timing = [
	{ t: "kv", en: "Start", zh: "开始", v: "0:18.2" },
	{ t: "kv", en: "End", zh: "结束", v: "0:34.0" },
	{ t: "kv", en: "Duration", zh: "时长", v: "15.8 s" },
];
const SEL = {
	zoom: {
		en: "Zoom",
		zh: "缩放",
		g: () => [
			gr("Zoom", "缩放", [
				sl("zA", "Amount", "倍数", 1, 4.5, 1.8, "×", 0.1),
				sg("zM", O(["Auto", "自动"], ["Manual", "手动"])),
				nt(
					"Auto follows the cursor. Manual stays on one point.",
					"自动跟随光标，手动固定在一点。",
				),
				pd("zP", "Manual position", "手动位置", 1),
			]),
			gr("All zooms", "全部缩放", [
				tg("zEarly", "Start zooms early", "提前开始缩放"),
			]),
		],
	},
	text: {
		en: "Text",
		zh: "文字",
		g: () => [
			gr("Content", "内容", [
				tg("tOn", "Enabled", "启用", true),
				{ t: "input", en: "Text", zh: "文字", ph: "Product demo" },
				sg("tAl", O(["Left", "左"], ["Centre", "中"], ["Right", "右"]), 1),
				tg("tIt", "Italic", "斜体"),
				tg("tAa", "AA", "AA"),
			]),
			gr("Style presets", "样式预设", [
				{ t: "sp", kind: "text" },
				sg(
					"tPre",
					O(
						["Titles", "标题"],
						["Lower thirds", "下方字幕条"],
						["Callouts", "标注"],
						["Statements", "陈述"],
						["Code", "代码"],
					),
				),
				{ t: "swatches", n: 4, solid: true },
			]),
			gr("Type", "字体", [
				se("tF", "Font family", "字体", fonts),
				se("tW", "Weight", "字重", weights, 2),
				sl("tS", "Size", "大小", 8, 400, 64),
				sl("tL", "Line height", "行高", 0.8, 2, 1.2, "", 0.05),
				sl("tT", "Letter spacing", "字间距", -2, 20, 0),
				sw("Color", "颜色", "#FFFFFF"),
				tg("tGr", "Gradient", "渐变"),
			]),
			gr(
				"Effects",
				"效果",
				[
					se(
						"tB",
						"Background",
						"背景",
						O(
							["None", "无"],
							["Box", "方框"],
							["Pill", "胶囊"],
							["Highlight", "高亮"],
						),
					),
					sl("tO", "Outline", "描边", 0, 12, 0),
					tg("tSh", "Shadow", "阴影"),
					tg("tGl", "Glow", "发光"),
					sl("tOp", "Opacity", "不透明度", 0, 100, 100, "%"),
				],
				{ shut: true },
			),
			gr(
				"Animation",
				"动画",
				[
					sg("tIO", O(["In", "入场"], ["Out", "出场"])),
					ti(
						"tAn",
						O(
							["None", "无"],
							["Fade", "淡入"],
							["Slide up", "上滑"],
							["Slide down", "下滑"],
							["Slide left", "左滑"],
							["Slide right", "右滑"],
							["Pop", "弹出"],
							["Zoom", "缩放"],
							["Bounce", "弹跳"],
							["Wipe", "擦除"],
							["Words", "逐词"],
							["Letters", "逐字"],
							["Tracking", "字距"],
							["Typewriter", "打字机"],
						),
						1,
						true,
					),
					sl("tD", "Duration", "时长", 0, 3, 0.4, " s", 0.05),
				],
				{ shut: true },
			),
			gr(
				"Layout",
				"布局",
				[
					sg("tLy", O(["Overlay", "叠加"], ["Fullscreen", "全屏"])),
					sl("tTr", "Screen transition", "画面过渡", 0.1, 1.5, 0.5, " s", 0.05),
				],
				{ shut: true },
			),
		],
	},
	captions: {
		en: "Caption",
		zh: "字幕",
		g: () => [
			gr("Caption", "字幕", [
				{ t: "input", en: "Text", zh: "文字", ph: "Now open the library" },
				...timing,
			]),
		],
	},
	keyboard: {
		en: "Keyboard",
		zh: "按键",
		g: () => [
			gr("Keyboard", "按键", [
				{ t: "input", en: "Keys", zh: "按键", ph: "Ctrl K" },
				nt(
					"A hand-made segment types its keys one by one. Use plus between keys of a shortcut, as in Ctrl+K.",
					"手动加入的片段会逐个打出按键。快捷键里的按键用加号连接，如 Ctrl+K。",
				),
				...timing,
				sl("ksF", "Fade duration", "淡入淡出时长", 0, 50, 15),
			]),
		],
	},
	audio: {
		en: "Audio",
		zh: "音频",
		g: () => [
			gr("Track", "音轨", [
				bt("Change track", "更换音轨"),
				tg("aOn", "Enabled", "启用", true),
				sl("aV", "Volume", "音量", -30, 12, -12, " dB", 0.5),
				sl("aI", "Fade in", "淡入", 0, 10, 1, " s", 0.1),
				sl("aOt", "Fade out", "淡出", 0, 10, 2, " s", 0.1),
			]),
			gr(
				"Library",
				"音频库",
				[
					{
						t: "list",
						items: O(
							["Lofi Beats", "Lofi Beats"],
							["Raindrops", "Raindrops"],
							["Sunday Mood", "Sunday Mood"],
							["Good Night", "Good Night"],
							["Empty Streets", "Empty Streets"],
							["Study", "Study"],
							["Cinematic", "Cinematic"],
							["Hip Hop", "Hip Hop"],
							["Cassette", "Cassette"],
							["Smooth", "Smooth"],
						),
					},
					bt("Import file", "导入文件"),
				],
				{ shut: true },
			),
		],
	},
	mask: {
		en: "Mask",
		zh: "遮罩",
		g: () => [
			gr("Mask", "遮罩", [
				{ t: "sp", kind: "mask" },
				sg("mK", O(["Sensitive", "敏感信息"], ["Highlight", "高亮"])),
				tg("mOn", "Enabled", "启用", true),
				sg(
					"mE",
					O(["Blur", "模糊"], ["Pixelate", "像素化"], ["Solid", "纯色"]),
					2,
				),
				{
					whenNot: ["mE", 2, 2],
					rows: [sl("mA", "Amount", "强度", 4, 80, 24)],
				},
				sl("mD", "Outside darkness", "外部暗度", 0, 100, 50, "%"),
				sl("mF", "Fade duration", "淡入淡出时长", 0, 100, 15),
			]),
		],
	},
	vtlay: {
		en: "Layout",
		zh: "布局",
		g: () => vtLayGroups(S.vt.layouts[S.sel.i], true),
	},
	layproj: {
		en: "Project layout",
		zh: "项目布局",
		g: () => vtLayGroups(S.vt.proj, false),
	},
	vtrack: {
		get en() {
			return `Video ${S.sel.i + 1}`;
		},
		get zh() {
			return `视频 ${S.sel.i + 1}`;
		},
		g: () => [
			vtFramingGroup(String(S.sel.i)),
			vtAudioGroup(S.sel.i, "Track audio", "轨道音频"),
		],
	},
	vtclip: {
		get en() {
			return `Video ${S.sel.k + 1} clip`;
		},
		get zh() {
			return `视频 ${S.sel.k + 1} 片段`;
		},
		g: () => {
			const { k, i } = S.sel;
			const c = S.vt.tracks[k].clips[i];
			return [
				gr("Clip", "片段", [
					{ t: "kv", en: "Source", zh: "来源", v: pick(c.l[0], c.l[1]) },
					{ t: "kv", en: "Start", zh: "开始", v: fmt(c.s) },
					{ t: "kv", en: "End", zh: "结束", v: fmt(c.e) },
					{ t: "kv", en: "Duration", zh: "时长", v: `${c.e - c.s} s` },
				]),
				gr("Clip audio", "片段音频", [
					tg(`vtCMute${k}_${i}`, "Mute", "静音", true),
					sl(`vtCVol${k}_${i}`, "Volume", "音量", 0, 200, 100, "%"),
				]),
				vtFramingGroup(String(k)),
				vtAudioGroup(k, "Track audio", "轨道音频"),
			];
		},
	},
	scene: {
		en: "Scene",
		zh: "场景",
		g: () => [
			...(vtOn() &&
			(S.vt.proj.kind !== FREE ||
				S.vt.layouts.some((x) => x.s < 190 && x.e > 150))
				? [
						gr("Video tracks", "视频轨", [
							nt(
								"A layout is active here, so the camera is drawn as in Default.",
								"这里有布局生效，摄像头按默认场景绘制。",
							),
						]),
					]
				: []),
			gr("Camera layout", "摄像头布局", [
				ti(
					"scL",
					O(
						["Default", "默认"],
						["Camera only", "仅摄像头"],
						["Hide camera", "隐藏摄像头"],
						["Split screen", "分屏"],
						["Floating", "悬浮"],
					),
					3,
				),
				sl("scI", "Transition in", "入场过渡", 0, 2, 0.3, " s", 0.05),
				sl("scO", "Transition out", "出场过渡", 0, 2, 0.3, " s", 0.05),
			]),
			gr("Panes", "分屏内容", [
				sl("scZ", "Screen zoom", "画面缩放", 100, 300, 100, "%"),
				pd("scP", "Screen position", "画面位置", 1),
				sl("scC", "Camera zoom", "摄像头缩放", 100, 300, 100, "%"),
				pd("scQ", "Camera position", "摄像头位置", 1),
			]),
		],
	},
	shot: {
		en: "3D shot",
		zh: "3D 镜头",
		g: () => [
			gr("Look", "外观", [
				bt("Play shot", "播放镜头"),
				sg("3k", O(["Moves", "运镜"], ["Angles", "角度"])),
				ti(
					"3l",
					O(
						["Glide across", "横向滑过"],
						["Drift down", "缓缓下移"],
						["Rising sweep", "上升扫过"],
						["Pull back", "后拉"],
						["Top down", "俯视"],
						["Tilt away", "倾斜离开"],
						["Unfold", "展开"],
						["Slide by", "滑过"],
					),
				),
				nt(
					"Sequences: Showcase, Product tour, Punch in",
					"镜头组：展示、产品导览、推近",
				),
			]),
			gr("Pose", "姿态", [
				{ t: "orbit" },
				sg("3p", O(["Start", "开始"], ["End", "结束"])),
				bt("Swap start and end", "交换开始和结束"),
				tg("3s", "Still shot", "静止镜头"),
				tg("3h", "Flip horizontally", "水平翻转"),
				tg("3v", "Flip vertically", "垂直翻转"),
				sl("3d", "Distance", "距离", 0.5, 10, 3, "", 0.1),
				sl("3r", "Roll", "滚转", -180, 180, 0, "°"),
				sl("3x", "Shift X", "X 偏移", -3, 3, 0, "", 0.1),
				sl("3y", "Shift Y", "Y 偏移", -3, 3, 0, "", 0.1),
			]),
			gr(
				"Depth blur",
				"景深模糊",
				[
					tg("3b", "Depth blur", "景深模糊"),
					{
						when: "3b",
						rows: [
							sl("3a", "Amount", "强度", 0, 100, 40),
							se(
								"3f",
								"Focus",
								"对焦",
								O(
									["Radial", "径向"],
									["Directional", "方向"],
									["Tilt shift", "移轴"],
								),
							),
						],
					},
				],
				{ shut: true },
			),
			gr(
				"Timing and advanced",
				"时间和高级",
				[
					se(
						"3m",
						"Motion style",
						"运动样式",
						O(
							["Linear", "线性"],
							["Smooth", "平滑"],
							["Ease in", "缓入"],
							["Ease out", "缓出"],
						),
						1,
					),
					sl("3ei", "Ease in", "缓入", 0, 2, 0.5, " s", 0.05),
					sl("3eo", "Ease out", "缓出", 0, 2, 0.5, " s", 0.05),
					sl("3ln", "Lens", "镜头", 10, 100, 45),
					sl("3rx", "Rotate X", "X 旋转", -90, 90, 0, "°"),
					sl("3ry", "Rotate Y", "Y 旋转", -50, 50, 0, "°"),
					bt("Reset camera", "重置相机"),
				],
				{ shut: true },
			),
		],
	},
	image: {
		en: "Image",
		zh: "图片",
		g: () => [
			gr("Image", "图片", [
				{ t: "input", en: "Name", zh: "名称", ph: "Logo" },
				bt("Center on canvas", "画布居中"),
				bt("Replace image", "替换图片"),
				tg("iOn", "Enabled", "启用", true),
				tg("iLock", "Lock aspect ratio", "锁定宽高比", true),
				tg("iH", "Flip horizontally", "水平翻转"),
				tg("iV", "Flip vertically", "垂直翻转"),
				sl("iR", "Rotation", "旋转", -180, 180, 0, "°"),
				sl("iC", "Rounding", "圆角", 0, 100, 0),
				sl("iO", "Opacity", "不透明度", 0, 100, 100, "%"),
			]),
		],
	},
	style: {
		en: "Style",
		zh: "样式",
		g: () => [
			gr("Style", "样式", [
				{ t: "sp", kind: "style" },
				{ t: "input", en: "Name", zh: "名称", ph: "Style 1" },
				tg("yOn", "Enabled", "启用", true),
				nt(
					"Overrides settings for this stretch of the video.",
					"覆盖这一段视频的设置。",
				),
				tg("yB", "Background and frame", "背景和外框", true),
				tg("yC", "Camera", "摄像头"),
				tg("yR", "Cursor", "光标"),
			]),
			gr(
				"Screen crop",
				"画面裁剪",
				[
					{ t: "kv", en: "Left", zh: "左", v: "0" },
					{ t: "kv", en: "Top", zh: "上", v: "0" },
					{ t: "kv", en: "Width", zh: "宽", v: "2560" },
					{ t: "kv", en: "Height", zh: "高", v: "1440" },
					bt("Reset crop", "重置裁剪"),
				],
				{ shut: true },
			),
			gr(
				"Camera only",
				"仅摄像头",
				[
					tg("yO", "Background", "背景"),
					sl("yP", "Padding", "内边距", 0, 40, 10, "%"),
				],
				{ shut: true },
			),
		],
	},
	shape: {
		en: "Shape",
		zh: "形状",
		g: () => {
			const kind = S.v.shK ?? 0;
			const boxed = kind === 2 || kind === 3;
			return [
				gr("Shape", "形状", [{ t: "sp", kind: "shape" }, ti("shK", SHAPES)]),
				gr("Stroke", "描边", [
					sw("Color", "颜色", "#FF4766"),
					sl("shW", "Width", "粗细", 1, 40, 6),
				]),
				...(boxed
					? [
							gr("Fill", "填充", [
								tg("shF", "Fill", "填充"),
								{
									when: "shF",
									rows: [
										sw("Color", "颜色", "#FF4766"),
										sl("shFo", "Opacity", "不透明度", 0, 100, 20, "%"),
									],
								},
								...(kind === 2
									? [sl("shR", "Corner radius", "圆角", 0, 100, 12)]
									: []),
							]),
						]
					: []),
				...(kind === 0
					? [
							gr("Arrowhead", "箭头", [
								sg(
									"shH",
									O(["Filled", "实心"], ["Open", "空心"], ["Double", "双向"]),
								),
							]),
						]
					: []),
				...(kind === 5
					? [gr("Step", "步骤", [st("shN", "Number", "编号", 1, 1, 1, 99)])]
					: []),
				gr("Look", "外观", [
					sl("shS", "Shadow", "阴影", 0, 100, 0),
					sl("shO", "Opacity", "不透明度", 0, 100, 100, "%"),
				]),
				gr(
					"Animation",
					"动画",
					[
						sg("shIO", O(["In", "入场"], ["Out", "出场"])),
						ti(
							"shA",
							O(
								["None", "无"],
								["Fade", "淡入淡出"],
								["Scale", "缩放"],
								["Draw on", "描绘"],
							),
							1,
							true,
						),
						sl("shD", "Duration", "时长", 0, 2, 0.3, " s", 0.05),
					],
					{ shut: true },
				),
			];
		},
	},
};

const clipSegs = [
	{ s: 0, e: 72, l: ["Clip 1", "片段 1"], speed: "1x" },
	{ s: 72, e: 130, l: ["Clip 2 · 2x", "片段 2 · 2x"], speed: "2x" },
	{ s: 130, e: 222, l: ["Clip 3", "片段 3"], speed: "1x" },
];
const words = [8, 22, 37, 52, 66, 84, 101, 118, 134, 149, 163, 180, 196, 208];
const TRACKS = [
	{
		id: "video",
		icon: "video",
		en: "Video",
		zh: "视频",
		tool: "clips",
		big: true,
		segs: clipSegs,
	},
	{
		id: "zoom",
		icon: "zoom-in",
		en: "Zoom",
		zh: "缩放",
		tool: "zoom",
		segs: [
			{ s: 18, e: 34, l: ["1.8×", "1.8×"] },
			{ s: 96, e: 120, l: ["2.0×", "2.0×"] },
		],
	},
	{
		id: "captions",
		icon: "captions",
		en: "Captions",
		zh: "字幕",
		tool: "captions",
		segs: words.map((s) => ({ s, e: s + 12, l: ["", ""] })),
	},
	{
		id: "text",
		icon: "type",
		en: "Text",
		zh: "文字",
		tool: "overlays",
		segs: [{ s: 4, e: 14, l: ["Product demo", "Product demo"] }],
	},
	{
		id: "shape",
		icon: "arrow-up-right",
		en: "Shape",
		zh: "形状",
		tool: "overlays",
		segs: [
			{ s: 36, e: 46, l: ["Arrow", "箭头"], kind: 0 },
			{ s: 48, e: 58, l: ["Step 1", "步骤 1"], kind: 5 },
		],
	},
	{
		id: "audio",
		icon: "eighth-notes",
		en: "Audio",
		zh: "音频",
		tool: "audio",
		segs: [{ s: 0, e: 222, l: ["Lofi Beats", "Lofi Beats"] }],
	},
	{
		id: "keyboard",
		icon: "keyboard",
		en: "Keyboard",
		zh: "按键",
		tool: "keyboard",
		segs: [
			{ s: 40, e: 44, l: ["", ""] },
			{ s: 90, e: 94, l: ["", ""] },
		],
	},
	{
		id: "style",
		icon: "sliders-horizontal",
		en: "Style",
		zh: "样式",
		tool: "scenes",
		segs: [{ s: 60, e: 100, l: ["Style 1", "样式 1"] }],
	},
	{
		id: "image",
		icon: "image",
		en: "Image",
		zh: "图片",
		tool: "overlays",
		segs: [{ s: 0, e: 30, l: ["Logo", "Logo"] }],
	},
	{
		id: "mask",
		icon: "mask",
		en: "Mask",
		zh: "遮罩",
		tool: "overlays",
		segs: [{ s: 140, e: 160, l: ["Sensitive", "敏感信息"] }],
	},
	{
		id: "shot",
		icon: "box",
		en: "3D",
		zh: "3D",
		tool: "scenes",
		segs: [{ s: 170, e: 186, l: ["Glide across", "横向滑过"] }],
	},
	{
		id: "scene",
		icon: "app-window",
		en: "Scene",
		zh: "场景",
		tool: "scenes",
		segs: [{ s: 150, e: 190, l: ["Split screen", "分屏"] }],
	},
];

const S = {
	variant: "A",
	tab: "background",
	sel: null,
	view: "edit",
	exStage: "form",
	exDrawn: false,
	noClips: false,
	blank: false,
	vt: null,
	vtHov: null,
	menuK: 0,
	menuXY: null,
	menuAt: null,
	slate: false,
	slateState: "idle",
	bc: [],
	recNote: false,
	look: null,
	hoverLook: null,
	savedShown: null,
	keysEmpty: false,
	keysGen: false,
	menu: null,
	dialog: null,
	playing: false,
	t: 48,
	split: false,
	display: null,
	v: {},
	shut: {},
	shown: new Set(["video", "zoom", "captions", "shape", "audio"]),
	side: "style",
	speed: 2,
	trs: { 1: { kind: 0 }, 2: null },
	trAt: 1,
	shapeTool: null,
	sp: {
		kind: "text",
		list: [{ n: ["Title card", "标题卡"] }, { n: ["Callout", "标注"] }],
		on: null,
		def: null,
		sub: null,
		fresh: false,
	},
	tx: {
		empty: false,
		search: false,
		hit: 0,
		clean: null,
		cats: [true, true, true, true],
		keep: new Set(),
		sel: null,
		shortened: false,
		offer: false,
	},
	manual: [],
	zoom: 1,
	quality: 1,
	aspect: 0,
	preset: 0,
	ex: {
		dest: 0,
		range: 0,
		clip: null,
		format: 0,
		codec: 0,
		res: 1,
		fps: 1,
		quality: 3,
		gres: 1,
		gfps: 2,
		gquality: 2,
		optimize: false,
		enhance: false,
		atype: 0,
		tracks: { screen: true, camera: true, mic: true, system: false },
		adv: false,
		cursor: false,
		bpp: false,
	},
};
const clips = () => (S.blank ? S.bc : clipSegs);
const slateOn = () => S.blank && S.slate;
const val = (c) => S.v[c.k] ?? c.val;
const shut = (g) => S.shut[g.en + g.zh] ?? Boolean(g.shut);
const display = () => S.display ?? "fit";
const percent = (value, min, max) =>
	((Number(value) - Number(min)) / (Number(max) - Number(min))) * 100;
S.sp.def = S.sp.list[0];
const inspected = () => (S.sel && S.sel.track !== "video" ? S.sel : null);

const FREE = -1;
const VT_KINDS = O(
	["Side by side", "并排"],
	["Top and bottom", "上下"],
	["Picture in picture", "画中画"],
	["Wipe", "擦除"],
	["Main only", "仅主轨"],
	["Video only", "仅视频轨"],
	["Grid", "宫格"],
	["1 large 2 small", "一大两小"],
);
const VT_TIPS = O(
	[
		"Main and the video track, split at the divider",
		"主轨和视频轨以分隔线为界左右排开",
	],
	["Main above, the video track below", "主轨在上，视频轨在下"],
	["The video track in a corner over Main", "视频轨放在主轨上方的一角"],
	["One frame, split at the divider", "同一画面以分隔线为界"],
	["Main alone, full frame", "只显示主轨，占满画面"],
	["The video track alone, full frame", "只显示视频轨，占满画面"],
	["Every picture in a grid", "所有画面排成宫格"],
	[
		"Main large on the left, the others stacked on the right",
		"主轨在左边占大块，其余叠在右边",
	],
);
const VT_CORNERS = O(
	["Top left", "左上"],
	["Top right", "右上"],
	["Bottom left", "左下"],
	["Bottom right", "右下"],
);
const VT_CLIPS = [
	["Product demo 2", "Product demo 2", 30, 190],
	["Onboarding walk", "Onboarding walk", 20, 200],
	["Clip.mp4", "Clip.mp4", 45, 212],
];
const vtSlot = (k) => {
	const mx = 3;
	const my = (mx * 16) / 9;
	const size = 30;
	const col = k % 3;
	const row = Math.floor(k / 3);
	return {
		l: 100 - mx - size - col * (size + mx),
		t: Math.max(0, 100 - my - size - row * (size + my)),
		w: size,
		h: size,
	};
};
const vtTrack = (k, clips = []) => ({ clips, pos: vtSlot(k) });
const vtNew = (kind = FREE) => ({
	tracks: [],
	layouts: [],
	main: { l: 0, t: 0, w: 100, h: 100 },
	proj: { kind, with: 0 },
});
const vtSample = (n = 1) => {
	const v = vtNew(n === 1 ? 0 : FREE);
	for (let k = 0; k < n; k++) {
		const [en, zh, s, e] = VT_CLIPS[k];
		v.tracks.push(vtTrack(k, [{ s, e, l: [en, zh] }]));
	}
	v.layouts =
		n === 1
			? [
					{ s: 0, e: 30, kind: 4, with: 0 },
					{ s: 60, e: 90, kind: 1, with: 0 },
					{ s: 90, e: 120, kind: 3, with: 0 },
					{ s: 120, e: 150, kind: 2, with: 0 },
					{ s: 150, e: 175, kind: 5, with: 0 },
				]
			: [
					{ s: 0, e: 30, kind: 4, with: 0 },
					{ s: 60, e: 90, kind: 0, with: 1 },
					{ s: 120, e: 150, kind: 6, with: 0 },
					{ s: 150, e: 175, kind: 7, with: 0 },
				];
	return v;
};
const sceneB = scene
	.replaceAll("#F2F1EC", "#EAF1EE")
	.replaceAll("#D9D6CB", "#CBDCD3")
	.replaceAll("#E2725B", "#4B7F6B")
	.replaceAll("#3E7CB1", "#E0B04C");
const sceneC = scene
	.replaceAll("#F2F1EC", "#F1EDF4")
	.replaceAll("#D9D6CB", "#DCD0E4")
	.replaceAll("#E2725B", "#8A5CC2")
	.replaceAll("#3E7CB1", "#2E9C8F");
const vtScene = (id) => (id === "m" ? scene : [sceneB, sceneC][Number(id) % 2]);
const vtOn = () => Boolean(S.vt?.tracks.length) && !S.audioOnly;
const vtIds = (v = S.vt) => ["m", ...v.tracks.map((_, k) => String(k))];
const vtName = (id) =>
	id === "m"
		? L("Main", "主轨")
		: L(`Video ${Number(id) + 1}`, `视频 ${Number(id) + 1}`);
const vtLayAt = (t, v = S.vt) =>
	v.layouts.find((x) => t >= x.s && t < x.e) ?? v.proj;
const vtWith = (lay, v = S.vt) =>
	String(Math.min(lay.with ?? 0, v.tracks.length - 1));
const vtSelLay = () =>
	S.sel?.track === "vtlay" ? S.vt.layouts[S.sel.i] : S.vt.proj;
const vtLayName = (lay) =>
	lay.kind === FREE ? L("Free", "自由") : L(...VT_KINDS[lay.kind]);
const vtPlays = (k, t) => S.vt.tracks[k].clips.some((c) => t >= c.s && t < c.e);
const vtOwn = (id, v = S.vt) =>
	id === "m" ? v.main : v.tracks[Number(id)].pos;
const vtParams = () => ({
	d: S.v.vtDiv ?? 50,
	size: S.v.vtSize ?? 30,
	corner: S.v.vtCorner ?? 1,
});
const vtPair = (kind, p) => {
	const full = { l: 0, t: 0, w: 100, h: 100, o: 1 };
	const gap = 1.6;
	const gapV = (gap * 16) / 9;
	if (kind === 0)
		return {
			a: { ...full, w: p.d - gap / 2 },
			b: { ...full, l: p.d + gap / 2, w: 100 - p.d - gap / 2 },
			bar: "v",
		};
	if (kind === 1)
		return {
			a: { ...full, h: p.d - gapV / 2 },
			b: { ...full, t: p.d + gapV / 2, h: 100 - p.d - gapV / 2 },
			bar: "h",
		};
	if (kind === 2) {
		const mx = 3;
		const my = (mx * 16) / 9;
		return {
			a: full,
			b: {
				l: p.corner % 2 ? 100 - p.size - mx : mx,
				t: p.corner < 2 ? my : 100 - p.size - my,
				w: p.size,
				h: p.size,
				o: 1,
			},
			bar: "",
		};
	}
	if (kind === 3)
		return {
			a: full,
			b: { ...full, clip: `inset(0 0 0 ${p.d}%)` },
			bar: "v",
		};
	if (kind === 4) return { a: full, b: { ...full, o: 0 }, bar: "" };
	return { a: { ...full, o: 0 }, b: full, bar: "" };
};
const vtRects = (v, lay, p) => {
	const ids = vtIds(v);
	const out = Object.fromEntries(
		ids.map((id) => [id, { ...vtOwn(id, v), o: 1 }]),
	);
	const gap = 1.6;
	const gapV = (gap * 16) / 9;
	if (lay.kind >= 0 && lay.kind <= 5) {
		const w = vtWith(lay, v);
		const f = vtPair(lay.kind, p);
		out.m = f.a;
		out[w] = f.b;
		return { rects: out, bar: f.bar, barId: w };
	}
	if (lay.kind === 6) {
		const cols = Math.ceil(Math.sqrt(ids.length));
		const rows = Math.ceil(ids.length / cols);
		const w = (100 - gap * (cols - 1)) / cols;
		const h = (100 - gapV * (rows - 1)) / rows;
		ids.forEach((id, i) => {
			out[id] = {
				l: (i % cols) * (w + gap),
				t: Math.floor(i / cols) * (h + gapV),
				w,
				h,
				o: 1,
			};
		});
	}
	if (lay.kind === 7) {
		const rest = ids.slice(1);
		const split = 200 / 3;
		const h = (100 - gapV * (rest.length - 1)) / rest.length;
		out.m = { l: 0, t: 0, w: split - gap / 2, h: 100, o: 1 };
		rest.forEach((id, i) => {
			out[id] = {
				l: split + gap / 2,
				t: i * (h + gapV),
				w: 100 - split - gap / 2,
				h,
				o: 1,
			};
		});
	}
	return { rects: out, bar: "", barId: null };
};
const vtFraming = (id) => ({
	fit: (S.v[`vtF${id}`] ?? 0) === 1,
	zoom: (S.v[`vtZ${id}`] ?? 100) / 100,
	px: S.v[`vtPx${id}`] ?? 0,
	py: S.v[`vtPy${id}`] ?? 0,
});
const VT_FRAME = { fit: false, zoom: 1, px: 0, py: 0 };
const vtPlace = (root, v, lay, p, state) => {
	const { rects, bar, barId } = vtRects(v, lay, p);
	const wipe = lay.kind === 3;
	if (wipe && state.empty[barId])
		rects.m = { ...rects.m, clip: `inset(0 ${100 - p.d}% 0 0)` };
	for (const el of root.querySelectorAll(".cp")) {
		const id = el.dataset.id;
		const r = rects[id];
		if (!r) continue;
		const f = state.frame?.[id] ?? VT_FRAME;
		el.style.left = `${r.l}%`;
		el.style.top = `${r.t}%`;
		el.style.width = `${r.w}%`;
		el.style.height = `${r.h}%`;
		el.style.opacity = r.o;
		el.style.pointerEvents = r.o ? "auto" : "none";
		el.querySelector(".cp-in").style.clipPath = r.clip ?? "inset(0 0 0 0%)";
		el.classList.toggle("empty", Boolean(state.empty[id]));
		el.classList.toggle("hov", state.hov === id);
		el.classList.toggle("fit", f.fit);
		el.classList.toggle("cover", wipe && id === barId);
		el.classList.toggle("wiped", wipe && id === barId);
		const svg = el.querySelector(".cp-in svg");
		svg?.setAttribute(
			"preserveAspectRatio",
			f.fit ? "xMidYMid meet" : "xMidYMid slice",
		);
		if (svg)
			svg.style.transform = `translate(${f.px}%, ${f.py}%) scale(${f.zoom})`;
	}
	const div = root.querySelector(".vt-div");
	div.className = `vt-div ${barId !== null && !state.empty[barId] ? bar : ""}`;
	if (bar === "v") {
		div.style.left = `${p.d}%`;
		div.style.top = "0";
	} else if (bar === "h") {
		div.style.top = `${p.d}%`;
		div.style.left = "0";
	}
};
const vtState = (t) => {
	const ids = vtIds();
	return {
		empty: Object.fromEntries(
			ids.map((id) => [
				id,
				id === "m" ? !clips().length : !vtPlays(Number(id), t),
			]),
		),
		frame: Object.fromEntries(ids.map((id) => [id, vtFraming(id)])),
		hov: S.vtHov,
	};
};
const vtApply = () => {
	const root = document.getElementById("vt");
	if (!root || !vtOn()) return;
	vtPlace(root, S.vt, vtLayAt(S.t), vtParams(), vtState(S.t));
};
const vtFree = () => {
	const lay = vtLayAt(S.t);
	if (lay.kind === FREE) return;
	const { rects } = vtRects(S.vt, lay, vtParams());
	for (const [id, r] of Object.entries(rects))
		if (r.o) Object.assign(vtOwn(id), { l: r.l, t: r.t, w: r.w, h: r.h });
	lay.kind = FREE;
};
const vtAdd = (m, k = "") =>
	`<div class="cp-add"><div class="menu-anchor"><button class="btn primary" data-act="menu" data-m="${m}" data-k="${k}" data-where="pane">${icon("plus")}${L("Add clip", "添加片段")}</button>${m === "addclips" ? addClipsMenu() : ""}</div></div>`;
const VT_HANDLES = ["tl", "tr", "bl", "br"];
const vtPane = (id, n, live, add = "") => {
	const z = id === "m" ? 1 : 2 + n - Number(id);
	const handles = live
		? VT_HANDLES.map(
				(h) =>
					`<i class="cp-h ${h}" data-h="${h}" title="${pick("Drag to resize", "拖动调整大小")}"></i>`,
			).join("")
		: "";
	const grip = live
		? ` data-grip title="${pick("Drag to move", "拖动移动")}"`
		: "";
	return `<div class="cp" data-id="${id}" style="z-index:${z}" title="${pick("Drag to reframe, scroll to zoom", "拖动调整取景，滚轮缩放")}"><div class="cp-in">${vtScene(id)}</div>${handles}<span class="cp-chip"${grip}>${icon("move")}${vtName(id)}</span>${add}</div>`;
};
const vtLayer = (v, id = "", live = false) => {
	const n = v.tracks.length;
	const panes = vtIds(v)
		.map((pid) => {
			const add = !live
				? ""
				: pid === "m"
					? clips().length
						? ""
						: vtAdd("addclips")
					: v.tracks[Number(pid)].clips.length
						? ""
						: vtAdd("vtadd", pid);
			return vtPane(pid, n, live, add);
		})
		.join("");
	return `<div class="vt ${live ? "live" : ""}" ${id ? `id="${id}"` : ""}>${panes}<i class="vt-div" style="z-index:${n + 3}"><b>${icon("arrow-left-right")}</b></i></div>`;
};
const vtGlyph = (kind) =>
	`<span class="lg k${kind}">${"<i></i>".repeat(kind === 6 ? 4 : kind === 7 ? 3 : 2)}</span>`;
const vtFramingGroup = (id) =>
	gr(
		id === "m" ? "Main framing" : `Video ${Number(id) + 1} framing`,
		id === "m" ? "主轨取景" : `视频 ${Number(id) + 1} 取景`,
		[
			sg(`vtF${id}`, O(["Fill", "填充"], ["Fit", "适应"])),
			sl(`vtZ${id}`, "Zoom", "缩放", 100, 300, 100, "%"),
			bt("Reset framing", "重置取景", ["vt-reset", id]),
		],
	);
const vtAudioGroup = (k, en, zh) =>
	gr(en, zh, [
		tg(`vtMute${k}`, "Mute", "静音", true),
		sl(`vtVol${k}`, "Volume", "音量", 0, 200, 100, "%"),
	]);
const vtLayGroups = (lay, seg) => {
	const kind = lay.kind;
	const n = S.vt.tracks.length;
	const pair = kind >= 0 && kind <= 5;
	return [
		gr("Layout", "布局", [
			{ t: "vtkinds" },
			...(n >= 2 && kind <= 5 ? [{ t: "vtwith" }] : []),
			...(kind === 2
				? [
						sl("vtSize", "Inset size", "画中画大小", 15, 50, 30, "%"),
						{ t: "vtcorner" },
					]
				: [0, 1, 3].includes(kind)
					? [sl("vtDiv", "Divider", "分隔线", 10, 90, 50, "%")]
					: []),
			...(seg
				? [
						sl("vtI", "Transition in", "入场过渡", 0, 2, 0.3, " s", 0.05),
						sl("vtO", "Transition out", "出场过渡", 0, 2, 0.3, " s", 0.05),
					]
				: []),
		]),
		vtFramingGroup("m"),
		...(pair ? [vtWith(lay)] : vtIds().slice(1)).map(vtFramingGroup),
	];
};
const vtAddTrack = () => {
	if (!S.vt) S.vt = vtNew();
	S.vt.tracks.push(vtTrack(S.vt.tracks.length));
};
const vtRemove = (k) => {
	S.vt.tracks.splice(k, 1);
	for (const lay of [S.vt.proj, ...S.vt.layouts])
		if ((lay.with ?? 0) >= k && lay.with > 0) lay.with -= 1;
	if (!S.vt.tracks.length) S.vt = null;
	if (["vtclip", "vtlay", "vtrack", "layproj"].includes(S.sel?.track))
		S.sel = null;
};
const addVtClip = (k, l) => {
	const list = S.vt.tracks[k].clips;
	const last = list.at(-1);
	const s = Math.min(TOTAL - 5, last ? last.e : Math.round(S.t));
	list.push({ s, e: Math.min(TOTAL, s + 60), l });
	S.sel = { track: "vtclip", k, i: list.length - 1 };
	S.side = "style";
};
const vtAnchor = (el) => {
	const edEl = document.getElementById("ed");
	const r = (el.closest(".gutter") ?? el).getBoundingClientRect();
	const e = edEl.getBoundingClientRect();
	const s = e.width / edEl.offsetWidth || 1;
	S.menuXY = {
		x: (r.left - e.left) / s,
		y: (r.bottom - e.top) / s,
		top: (r.top - e.top) / s,
	};
};
const vtMenuAt = (fallback, w = 220) => {
	const p = S.menuXY;
	if (!p) return `${fallback};width:${w}px`;
	const x = Math.max(8, Math.min(p.x, 1275 - w - 8));
	return `left:${x}px;${p.y + 210 < 800 ? `top:${p.y + 4}px` : `bottom:${800 - p.top + 4}px`};width:${w}px`;
};
const tx = () => TX[FE.state.lang === "en" ? "en" : "zh"];
const txRange = () =>
	S.tx.sel
		? [Math.min(...S.tx.sel), Math.min(Math.max(...S.tx.sel), tx().length - 1)]
		: null;
const txQuery = () => pick("library", "资源库");
const txMatches = () =>
	tx()
		.map((w, i) => (w.text.toLowerCase().includes(txQuery()) ? i : -1))
		.filter((i) => i >= 0);
const txFillers = () =>
	tx()
		.map((w, i) => ({ w, i }))
		.filter(({ w }) => w.kind >= 0 && !w.cut && S.tx.cats[w.kind]);
const pauses = () =>
	S.tx.shortened ? [] : PAUSES.filter((p) => p.len > (S.v.pzL ?? 1));
const eqPreset = () => S.v.eqPreset ?? 3;
const eqBand = () => S.v.eqBand ?? 1;
const eqHz = (b) =>
	S.v[`eqF${eqPreset()}${b}`] ?? (b ? EQ_HZ[b] : EQ_CURVES[eqPreset()][0]);
const eqGain = (b) => S.v[`eqG${eqPreset()}${b}`] ?? EQ_CURVES[eqPreset()][b];
const eqQ = (b) => S.v[`eqQ${eqPreset()}${b}`] ?? 1;
const eqCustom = () =>
	Object.keys(S.v).some((key) =>
		["F", "G", "Q"].some((part) => key.startsWith(`eq${part}${eqPreset()}`)),
	);
const eqX = (hz) => (Math.log(hz / 20) / Math.log(1000)) * 312;
const eqY = (db) => 66 - (db / 15) * 60;
const eqResponse = (hz) => {
	let db = -12 * Math.max(0, Math.log2(eqHz(0) / hz));
	for (let b = 1; b < 5; b += 1) {
		const octaves = Math.log2(hz / eqHz(b));
		db += eqGain(b) * Math.exp(-((octaves * eqQ(b)) ** 2));
	}
	return Math.max(-15, Math.min(15, db));
};
const eqGraph = () => {
	const points = [];
	for (let i = 0; i <= 96; i += 1) {
		const hz = 20 * 1000 ** (i / 96);
		points.push(
			`${((i / 96) * 312).toFixed(1)},${eqY(eqResponse(hz)).toFixed(1)}`,
		);
	}
	const grid = [100, 1000, 10000]
		.map(
			(hz, i) =>
				`<path class="grid" d="M${eqX(hz).toFixed(1)} 6V126"/><text x="${eqX(hz).toFixed(1)}" y="144">${["100", "1k", "10k"][i]}</text>`,
		)
		.join("");
	const handles = EQ_BANDS.map((band, b) => {
		const hz = eqHz(b);
		return `<circle class="${eqBand() === b ? "on" : ""}" data-act="set" data-k="eqBand" data-v="${b}" cx="${eqX(hz).toFixed(1)}" cy="${eqY(eqResponse(hz)).toFixed(1)}" r="5"><title>${pick(band[0], band[1])}</title></circle>`;
	}).join("");
	return `<svg class="eq" id="eq-graph" viewBox="0 0 312 150" role="img" aria-label="${pick("Voice EQ curve", "人声 EQ 曲线")}">${grid}<path class="grid" d="M0 6H312M0 126H312"/><path class="zero" d="M0 66H312"/><polyline class="curve" points="${points.join(" ")}"/>${handles}</svg>`;
};
const eqRows = () => {
	const clip = S.sel?.track === "video" ? S.sel.i + 1 : null;
	const p = eqPreset();
	const b = eqBand();
	const scope = `<div class="f"><span>${L("Applies to", "应用于")}</span><div class="ctl"><span class="tag">${clip ? L(`Clip ${clip}`, `片段 ${clip}`) : L("All clips", "所有片段")}</span>${eqCustom() ? `<span class="tag">${L("Custom", "自定义")}</span>` : ""}</div></div>`;
	if (p === 0) return scope + row(ti("eqPreset", EQ_PRESETS, 3));
	const declick = `<div class="f"><span>${L("De-click", "去口水音")}</span><div class="ctl"><div class="seg-row">${O(
		["Off", "关闭"],
		["Light", "轻度"],
		["Strong", "强力"],
	)
		.map(
			(o, i) =>
				`<button class="${(S.v.eqClick ?? 0) === i ? "on" : ""}" data-act="set" data-k="eqClick" data-v="${i}">${L(o[0], o[1])}</button>`,
		)
		.join("")}</div></div></div>`;
	return [
		scope,
		eqCustom()
			? row(ti("eqPreset", EQ_PRESETS, 3)).replace("tile on", "tile")
			: row(ti("eqPreset", EQ_PRESETS, 3)),
		eqGraph(),
		row(sg("eqBand", EQ_BANDS, 1)),
		row(
			sl(
				`eqF${p}${b}`,
				"Frequency (Hz)",
				"频率（Hz）",
				20,
				20000,
				eqHz(b),
				"",
				10,
			),
		),
		...(b
			? [
					row(
						sl(`eqG${p}${b}`, "Gain", "增益", -15, 15, eqGain(b), " dB", 0.5),
					),
					row(sl(`eqQ${p}${b}`, "Q", "Q", 0.3, 6, 1, "", 0.1)),
				]
			: []),
		declick,
		...(clip ? [row(bt("Apply to all", "应用到全部"))] : []),
	].join("");
};

const row = (c) => {
	if (c.whenIs !== undefined) {
		const [k, v, d] = c.whenIs;
		return (S.v[k] ?? d) === v ? c.rows.map(row).join("") : "";
	}
	if (c.whenNot !== undefined) {
		const [k, v, d] = c.whenNot;
		return (S.v[k] ?? d) !== v ? c.rows.map(row).join("") : "";
	}
	if (c.when !== undefined) {
		return (S.v[c.when] ?? false) ||
			(c.when === "cursor" && S.v.cursor === undefined) ||
			(c.when === "curSmooth" && S.v.curSmooth === undefined)
			? c.rows.map(row).join("")
			: "";
	}
	switch (c.t) {
		case "sl": {
			const v = val(c);
			return `<div class="f sl"><label for="r-${c.k}" title="${pick(c.en, c.zh)}">${L(c.en, c.zh)}</label><div class="ctl"><input type="range" id="r-${c.k}" style="--p:${percent(v, c.min, c.max)}%" data-range="${c.k}" data-unit="${c.unit}" min="${c.min}" max="${c.max}" step="${c.step}" value="${v}"><output>${v}${c.unit}</output></div></div>`;
		}
		case "tg":
			return `<div class="f"><span title="${pick(c.en, c.zh)}">${L(c.en, c.zh)}</span><div class="ctl"><button class="switch ${val(c) ? "on" : ""}" data-act="tg" data-k="${c.k}" data-d="${c.val ? 1 : 0}" aria-label="${pick(c.en, c.zh)}"></button></div></div>`;
		case "se": {
			const o = c.opts[val(c)];
			return `<div class="f"><span title="${pick(c.en, c.zh)}">${L(c.en, c.zh)}</span><div class="ctl"><button class="pick" data-act="cycle" data-k="${c.k}" data-n="${c.opts.length}" data-d="${c.val}"><span>${L(o[0], o[1])}</span>${icon("chevron-down")}</button></div></div>`;
		}
		case "sg":
			return `<div class="seg-row">${c.opts.map((o, i) => `<button class="${val(c) === i ? "on" : ""}" data-act="set" data-k="${c.k}" data-v="${i}">${L(o[0], o[1])}</button>`).join("")}</div>`;
		case "ti":
			return `<div class="tiles ${c.four ? "four" : ""}">${c.opts.map((o, i) => `<button class="tile ${val(c) === i ? "on" : ""}" data-act="set" data-k="${c.k}" data-v="${i}"${o[3] ? ` title="${pick(o[3][0], o[3][1])}"` : ""}>${o[2] ? icon(o[2]) : ""}${L(o[0], o[1])}</button>`).join("")}</div>`;
		case "eq":
			return eqRows();
		case "sp": {
			const name = S.sp.on?.n ?? ["Custom style", "自定义样式"];
			return `<button class="pick sp ${S.menu === "sp" ? "on" : ""}" data-act="menu" data-m="sp" data-kind="${c.kind}" title="${pick("Style presets", "样式预设")}">${icon("palette")}<span>${L(name[0], name[1])}</span>${icon("chevron-down")}</button>`;
		}
		case "st": {
			const v = val(c);
			return `<div class="f"><span>${L(c.en, c.zh)}</span><div class="ctl stepper"><button class="ib" data-act="step" data-k="${c.k}" data-by="${-c.step}" data-min="${c.min}" data-max="${c.max}" data-d="${c.val}" aria-label="${pick("Decrease", "减少")}">${icon("minus")}</button><b class="tnum">${Number(v).toFixed(c.step < 1 ? 1 : 0)}${c.unit}</b><button class="ib" data-act="step" data-k="${c.k}" data-by="${c.step}" data-min="${c.min}" data-max="${c.max}" data-d="${c.val}" aria-label="${pick("Increase", "增加")}">${icon("plus")}</button></div></div>`;
		}
		case "sw":
			return `<div class="f"><span>${L(c.en, c.zh)}</span><div class="ctl"><span class="swatch"><i style="background:${c.color}"></i>${c.color}</span></div></div>`;
		case "nt":
			return `<p class="note">${L(c.en, c.zh)}</p>`;
		case "bt":
			return `<button class="line-btn" ${c.act ? `data-act="${c.act[0]}" data-v="${c.act[1]}"` : ""}>${L(c.en, c.zh)}</button>`;
		case "link":
			return `<button class="ib" style="align-self:flex-start">${L(c.en, c.zh)}</button>`;
		case "pd":
			return `<div class="f full"><span>${L(c.en, c.zh)}</span><div class="ctl"><div class="pad">${[0, 1, 2, 3, 4, 5].map((i) => `<button class="${val(c) === i ? "on" : ""}" data-act="set" data-k="${c.k}" data-v="${i}" aria-label="${i}"></button>`).join("")}</div></div></div>`;
		case "input":
			return `<div class="f"><span>${L(c.en, c.zh)}</span><div class="ctl"><div class="input" style="height:28px;width:100%"><input value="${c.ph}" aria-label="${c.en}"></div></div></div>`;
		case "kv":
			return `<div class="f"><span>${L(c.en, c.zh)}</span><div class="ctl tnum">${c.v}</div></div>`;
		case "sync":
			return `<div class="f"><span>${L(c.en, c.zh)}</span><div class="ctl tnum">0 ms <button class="ib">−10</button><button class="ib">+10</button></div></div>`;
		case "stops":
			return `<div class="f full"><span>${L("Colours, 2 to 5 stops", "颜色，2 到 5 个色标")}</span><div class="ctl"><div class="tile" style="width:100%;min-height:20px;padding:0;background:linear-gradient(90deg,#4785ff,#ff4766,#ffd400)"></div></div></div>`;
		case "vtkinds": {
			const lay = vtSelLay();
			const many = S.vt.tracks.length >= 2;
			const free =
				lay.kind === FREE
					? `<p class="lay-free" title="${pick("Pictures stay where you put them. Pick a layout to place them again.", "画面停在你摆放的位置。选一个布局重新摆放。")}">${icon("move")}${L("Free", "自由")}</p>`
					: "";
			return `${free}<div class="tiles">${VT_KINDS.map((o, i) => (i >= 6 && !many ? "" : `<button class="tile ${lay.kind === i ? "on" : ""}" data-act="vt-kind" data-v="${i}" title="${pick(...VT_TIPS[i])}">${vtGlyph(i)}${L(o[0], o[1])}</button>`)).join("")}</div>`;
		}
		case "vtwith":
			return `<div class="f"><span>${L("With", "搭配")}</span><div class="ctl"><button class="pick" data-act="vt-with" title="${pick("The video track this layout places with Main", "这个布局和主轨搭配摆放的视频轨")}"><span>${vtName(vtWith(vtSelLay()))}</span>${icon("chevron-down")}</button></div></div>`;
		case "vtcorner":
			return `<div class="f"><span>${L("Corner", "角落")}</span><div class="ctl"><div class="corner">${VT_CORNERS.map((o, i) => `<button class="${(S.v.vtCorner ?? 1) === i ? "on" : ""}" data-act="set" data-k="vtCorner" data-v="${i}" aria-label="${pick(o[0], o[1])}" title="${pick(o[0], o[1])}"></button>`).join("")}</div></div></div>`;
		case "orbit":
			return `<div class="f full"><span>${L("Drag to orbit", "拖动环绕")}</span><div class="ctl"><div class="tile" style="width:100%;min-height:96px">${icon("box", "lg")}</div></div></div>`;
		case "list":
			return `<div class="listing">${c.items.map((o) => `<button>${icon("eighth-notes")}${o[0]}</button>`).join("")}</div>`;
		case "swatches": {
			const hues = [
				"#FFFFFF",
				"#1F3FD8",
				"#1E1F24",
				"#4B7F6B",
				"#E2725B",
				"#E0B04C",
				"#5B4B8A",
				"#3E7CB1",
				"#C98FA7",
				"#2B3A55",
				"#F2F1EC",
				"#264D47",
			];
			const n = Math.min(c.n, 12);
			return `<div class="tiles four">${Array.from({ length: n }, (_, i) => {
				const a = hues[i % hues.length];
				const b = hues[(i + 4) % hues.length];
				return `<button class="tile ${i === (S.v.sw ?? 1) ? "on" : ""}" data-act="swatch" data-a="${a}" data-b="${c.grad ? b : a}" data-i="${i}" style="min-height:34px;padding:3px"><i style="background:${c.grad ? `linear-gradient(135deg,${a},${b})` : a}"></i></button>`;
			}).join("")}</div>`;
		}
		case "bgbody": {
			const keys = [
				"desktop",
				"wallpaper",
				"image",
				"color",
				"gradient",
				"animated",
			];
			return body(bgBodies[keys[S.v.bgKind ?? 4]]);
		}
		default:
			return "";
	}
};
const body = (rows) =>
	rows.map((r) => (r.rows && r.en ? group(r) : row(r))).join("");
const group = (g) =>
	`<div class="grp ${shut(g) ? "shut" : ""}"><button data-act="fold" data-g="${g.en + g.zh}" data-d="${g.shut ? 1 : 0}">${L(g.en, g.zh)}${icon("chevron-down")}</button>${
		shut(g)
			? ""
			: `<div class="grp-body">${body(g.rows)}${g.sub ? group(g.sub) : ""}</div>`
	}</div>`;

const ADD_CLIPS = [
	["recording", "clapperboard", "From a recording", "来自录制"],
	["mp4", "film", "From an MP4 file", "来自 MP4 文件"],
];
const RECORDINGS = [
	["Product demo", "Product demo", "3:42", false],
	["Onboarding walk", "Onboarding walk", "1:58", false],
	["Untitled", "未命名", "", true],
];
const addClipsMenu = (m = "addclips", style = "") => {
	const b = m === "vtadd";
	const rec = b ? "vtrec" : "recpick";
	const open = style
		? `<div class="pop menu" style="${style}">`
		: '<div class="pop menu inline">';
	if (S.menu === rec)
		return `${open}<div class="t">${L("From a recording", "来自录制")}</div>${RECORDINGS.map(([en, zh, dur], i) => `<button data-act="${b ? "vt-clip" : "rec-pick"}" data-v="${i}"><span class="grow">${L(en, zh)}</span><em class="tnum">${dur}</em></button>`).join("")}${S.recNote ? `<p class="note warn">${L("This project has no recording to add as a clip", "这个项目里没有可添加的录制")}</p>` : ""}</div>`;
	if (S.menu === m)
		return `${open}${ADD_CLIPS.map(([id, ic, en, zh]) => (id === "recording" ? `<button data-act="menu" data-m="${rec}" data-where="${S.menuAt ?? ""}">${icon(ic)}<span class="grow">${L(en, zh)}</span>${icon("chevron-right")}</button>` : `<button data-act="${b ? "vt-clip" : "add"}" data-v="${b ? "mp4" : "clip"}">${icon(ic)}<span class="grow">${L(en, zh)}</span></button>`)).join("")}</div>`;
	return "";
};
const clipsPanel = () => `<div class="grp-body" style="padding-top:8px">
	<div class="listing">${clips()
		.map(
			(c) =>
				`<div class="clip-row"><span class="thumb">${scene}</span><span>${L(c.l[0], c.l[1])}<small class="tnum">${fmt(c.e - c.s)} · ${c.speed}</small></span></div>`,
		)
		.join("")}</div>
	<button class="line-btn">${L("Record a new clip", "录制新片段")}</button>
	<div class="menu-anchor"><button class="line-btn ${S.menu === "addclips" || S.menu === "recpick" ? "on" : ""}" data-act="menu" data-m="addclips">${icon("plus")}${L("Add clips", "添加片段")}</button>${addClipsMenu()}</div>
	<p class="note">${L("Drag to reorder. Rename and delete are on each row.", "拖动排序。重命名和删除在每一行上。")}</p>
</div>`;
const panelBody = () => {
	const sel = inspected();
	if (sel) {
		const def = SEL[sel.track] ?? SEL.zoom;
		return def.g().map(group).join("");
	}
	const visuals =
		S.audioOnly && S.tab === "background"
			? [
					gr("Visuals", "视觉效果", [
						tg("aoVis", "Show visuals", "显示视觉效果"),
						{
							when: "aoVis",
							rows: [ti("aoStyle", AO_STYLES), sg("aoSize", AO_SIZES, 1)],
						},
					]),
				]
			: [];
	return [...visuals, ...groups[S.tab]()].map(group).join("");
};
const panel = () => {
	const sel = inspected();
	const def = sel ? (SEL[sel.track] ?? SEL.zoom) : TABS[S.tab];
	const head = sel
		? `<b>${L(def.en, def.zh)}</b>${sel.track === "captions" ? `<button class="ib" data-act="cap-style" title="${pick("Caption style", "字幕样式")}">${icon("captions")}${L("Caption style", "字幕样式")}</button>` : ""}${sel.track === "layproj" ? "" : `<button class="ib" data-act="delete-sel" title="${pick("Delete", "删除")}">${icon("trash")}</button>`}<button class="ib" data-act="deselect">${L("Done", "完成")}</button>`
		: `<b>${L(def.en, def.zh)}</b>`;
	return `<div class="panel"><div class="panel-head">${head}</div><div class="panel-body" id="panel-body">${panelBody()}</div></div>`;
};
const txRow = (at, text, more = "") =>
	`<div class="tx-row"><span class="stamp tnum">${fmt(at)}</span><span class="grow">${text}</span><button class="ib" data-act="tx-listen" data-v="${at}" title="${pick("Listen", "试听")}">${icon("play")}</button>${more}</div>`;
const cleanUp = () => {
	const words = tx();
	const onPauses = S.tx.clean === "pauses";
	const tabs = `<div class="seg block">${[
		["fillers", "Filler words", "语气词"],
		["pauses", "Pauses", "停顿"],
	]
		.map(
			([v, en, zh]) =>
				`<button class="${S.tx.clean === v ? "on" : ""}" data-act="tx-tab" data-v="${v}">${L(en, zh)}</button>`,
		)
		.join("")}</div>`;
	if (onPauses) {
		const list = pauses();
		const saved = list
			.reduce((sum, p) => sum + p.len - (S.v.pzK ?? 0.5), 0)
			.toFixed(1);
		return `<div class="tx-clean">${tabs}
			${row(st("pzL", "Pauses longer than", "停顿长于", 1, 0.1, 0.3, 5, " s"))}
			${row(st("pzK", "Shorten to", "缩短到", 0.5, 0.1, 0.1, 2, " s"))}
			${
				list.length
					? `${list.map((p) => txRow(p.at, `<span class="tnum">${p.len.toFixed(1)} s</span>`)).join("")}<p class="note tnum">${L(`${list.length} ${list.length === 1 ? "pause" : "pauses"}, saves ${saved} s`, `${list.length} 处停顿，节省 ${saved} s`)}</p><button class="line-btn" data-act="tx-shorten">${L("Shorten", "缩短")}</button>`
					: `<p class="note">${L("No pauses that long", "没有这么长的停顿")}</p>`
			}</div>`;
	}
	const counts = FILLERS.map(
		(_, kind) => words.filter((w) => w.kind === kind && !w.cut).length,
	);
	const listed = txFillers();
	const going = listed.filter(({ i }) => !S.tx.keep.has(i));
	return `<div class="tx-clean">${tabs}
		<div class="seg-row">${FILLERS.map((f, kind) => `<button class="${S.tx.cats[kind] ? "on" : ""}" data-act="tx-cat" data-v="${kind}">${L(f[0], f[1])} ${counts[kind]}</button>`).join("")}</div>
		${
			listed.length
				? `${listed
						.map(({ w, i }) =>
							txRow(
								w.at,
								`${words[i - 1]?.p === w.p ? words[i - 1].text : ""} <mark>${w.text}</mark> ${words[i + 1]?.p === w.p ? words[i + 1].text : ""}`,
								`<button class="check ${S.tx.keep.has(i) ? "" : "on"}" data-act="tx-keep" data-i="${i}" aria-label="${S.tx.keep.has(i) ? pick("Remove this one", "移除这一处") : pick("Keep this one", "保留这一处")}">${icon("check", "sm")}</button>`,
							),
						)
						.join(
							"",
						)}<button class="line-btn" data-act="tx-remove" ${going.length ? "" : "disabled"}>${L(`Remove ${going.length}`, `移除 ${going.length} 处`)}</button>`
				: `<p class="note">${L("No filler words left", "没有语气词了")}</p>`
		}</div>`;
};
const txOffer = () =>
	S.tx.offer && !S.shown.has("captions")
		? `<div class="tx-offer">${icon("captions")}<span class="grow">${L("Add captions to your video?", "要给视频添加字幕吗？")}</span><button class="btn primary sm" data-act="cap-offer" data-v="add">${L("Add captions", "添加字幕")}</button><button class="btn ghost sm" data-act="cap-offer" data-v="skip">${L("Not now", "以后再说")}</button></div>`
		: "";
const transcript = () => {
	const words = tx();
	const title = `<b>${L("Transcript", "转写")}${S.tx.empty ? "" : `<small>${L(`${words.length} words`, `${words.length} 个词`)}</small>`}</b>`;
	if (S.tx.empty)
		return `<div class="panel"><div class="panel-head">${title}</div><div class="side-empty">${icon("scan-text", "lg")}<p>${L("Words spoken in this recording appear here.", "这段录制里说的话会出现在这里。")}</p><button class="line-btn" data-pact="tx-make">${L("Transcribe", "转写")}</button></div></div>`;
	const range = txRange();
	const matches = S.tx.search ? txMatches() : [];
	const hit = matches[S.tx.hit % Math.max(1, matches.length)];
	const now = words.reduce(
		(best, w, i) => (w.at <= S.t && S.t - w.at < 1.6 ? i : best),
		-1,
	);
	const word = (w, i) =>
		i === S.tx.edit
			? `<input class="w-edit" id="w-edit" value="${w.text}" size="${Math.max(2, w.text.length)}" aria-label="${pick("Correct this word", "修正这个词")}" title="${pick("Enter to save, Esc to cancel, Tab for the next word", "Enter 保存，Esc 取消，Tab 跳到下一个词")}">`
			: `<span class="w ${w.cut ? "cut" : ""} ${range && i >= range[0] && i <= range[1] ? "sel" : ""} ${i === now ? "now" : ""} ${S.tx.clean === "fillers" && w.kind >= 0 && !w.cut ? "fill" : ""} ${matches.includes(i) ? "hit" : ""} ${i === hit ? "at" : ""}" data-act="word" data-i="${i}">${w.text}</span>`;
	const paragraphs = [0, 1, 2]
		.map((p) => {
			const own = words.map((w, i) => ({ w, i })).filter(({ w }) => w.p === p);
			return `<div class="tx-p"><span class="stamp tnum">${fmt(own[0].w.at)}</span><p>${own.map(({ w, i }) => word(w, i)).join(pick(" ", ""))}</p></div>`;
		})
		.join("");
	const search = S.tx.search
		? `<div class="tx-bar"><div class="input">${icon("search")}<input value="${txQuery()}" aria-label="${pick("Find in transcript", "在转写中查找")}"></div><span class="tnum">${matches.length ? L(`${(S.tx.hit % matches.length) + 1} of ${matches.length}`, `${(S.tx.hit % matches.length) + 1}/${matches.length}`) : L("No matches", "无匹配")}</span><button class="ib" data-act="tx-step" data-v="-1" title="${pick("Previous match", "上一个")}  Shift+Enter">${icon("chevron-up")}</button><button class="ib" data-act="tx-step" data-v="1" title="${pick("Next match", "下一个")}  Enter">${icon("chevron-down")}</button><button class="ib" data-act="tx-cut-matches" title="${pick("Cut all matches", "剪掉全部匹配")}">${icon("scissors")}</button></div>`
		: "";
	let foot = "";
	if (range) {
		const picked = words.slice(range[0], range[1] + 1);
		const count = picked.length;
		foot = `<div class="tx-foot"><span class="grow tnum">${L(`${count} ${count === 1 ? "word" : "words"} · ${(count * 0.8).toFixed(1)} s`, `${count} 个词 · ${(count * 0.8).toFixed(1)} s`)}</span><button class="ib" data-act="tx-cut">${picked.every((w) => w.cut) ? `${icon("rotate-ccw")}${L("Restore", "恢复")}` : `${icon("scissors")}${L("Cut", "剪掉")}`}<span class="kbd">Del</span></button></div>`;
	}
	return `<div class="panel"><div class="panel-head">${title}<button class="ib" data-act="tx-add" title="${pick("Add caption at playhead", "在播放头处添加字幕")}" aria-label="${pick("Add caption at playhead", "在播放头处添加字幕")}">${icon("plus")}</button><button class="ib ${S.menu === "capdl" ? "on" : ""}" data-act="menu" data-m="capdl" title="${pick("Download captions", "下载字幕")}" aria-label="${pick("Download captions", "下载字幕")}">${icon("download")}</button><button class="ib ${S.tx.search ? "on" : ""}" data-act="tx-search" title="${pick("Find", "查找")}  Ctrl+F">${icon("search")}</button><button class="ib ${S.tx.clean ? "on" : ""}" data-act="tx-clean">${icon("eraser")}${L("Clean up", "清理")}</button></div>${search}${S.tx.clean ? cleanUp() : ""}${txOffer()}${S.tx.note ? `<div class="tx-note">${icon("info")}<span class="grow">${L(...S.tx.note)}</span></div>` : ""}<div class="panel-body tx-body" id="panel-body">${paragraphs}</div>${foot}</div>`;
};
const SIDE = [
	["style", "Style", "样式"],
	["transcript", "Transcript", "转写"],
	["clips", "Clips", "片段"],
];
const side = () => {
	const tab = inspected() ? "style" : S.side;
	const body =
		tab === "style"
			? `${rail()}${panel()}`
			: tab === "transcript"
				? transcript()
				: `<div class="panel"><div class="panel-head"><b>${L("Clips", "片段")}<small>${L(`${clips().length} clips`, `${clips().length} 个片段`)}</small></b></div><div class="panel-body" id="panel-body">${clipsPanel()}</div></div>`;
	return `<div class="side"><div class="side-tabs"><div class="seg block">${SIDE.map(([v, en, zh]) => `<button class="${tab === v ? "on" : ""}" data-act="side" data-v="${v}">${L(en, zh)}</button>`).join("")}</div></div><div class="side-body">${body}</div></div>`;
};

const titlebar = () => `<div class="titlebar">
	<span class="name">${S.blank ? L("Untitled", "未命名") : "Product demo"}<em>.ever</em></span>
	<button class="ib" title="${pick("Show in Explorer", "在资源管理器中显示")}">${icon("folder")}</button>
	<button class="ib" data-act="dialog" data-d="delete" title="${pick("Delete recording", "删除录制")}">${icon("trash")}</button>
	<span class="grow"></span>
	<button class="ib" title="${pick("Undo", "撤销")} Ctrl+Z">${icon("undo-2")}</button>
	<button class="ib" title="${pick("Redo", "重做")} Ctrl+Y">${icon("redo-2")}</button>
	<span class="sep"></span>
	<button class="ib ${S.menu === "presets" ? "on" : ""}" data-act="menu" data-m="presets">${icon("bookmark")}${L("Presets", "预设")}${icon("chevron-down")}</button>
	<button class="export-btn" data-act="export" ${slateOn() ? "disabled" : ""}>${L("Export", "导出")}</button>
	<span class="caption">${glyphs.minimize}</span><span class="caption">${glyphs.maximize}</span><span class="caption">${glyphs.close}</span>
</div>`;

const aspects = [
	["Auto", "自动"],
	["Wide 16:9", "宽屏 16:9"],
	["Vertical 9:16", "竖屏 9:16"],
	["Square 1:1", "方形 1:1"],
	["Classic 4:3", "经典 4:3"],
	["Tall 3:4", "高屏 3:4"],
];
const toolbar = () =>
	S.audioOnly && !S.v.aoVis
		? `<div class="toolbar"><span class="grow"></span></div>`
		: `<div class="toolbar">
	<button class="ib ${S.menu === "aspect" ? "on" : ""}" data-act="menu" data-m="aspect">${icon("proportions")}${L(...aspects[S.aspect])}${icon("chevron-down")}</button>
	<button class="ib" data-act="dialog" data-d="crop">${icon("crop")}${L("Crop", "裁剪")}</button>
	<button class="ib ${S.menu === "snapshot" ? "on" : ""}" data-act="menu" data-m="snapshot" title="${pick("Snapshot", "快照")}">${icon("image")}${L("Snapshot", "快照")}${icon("chevron-down")}</button>
	<button class="ib ${S.menu === "shapes" || S.shapeTool !== null ? "on" : ""}" data-act="menu" data-m="shapes" title="${pick("Draw a shape", "绘制形状")}">${icon(S.shapeTool === null ? "arrow-up-right" : SHAPES[S.shapeTool][2])}${L("Shapes", "形状")}${icon("chevron-down")}</button>
	<span class="grow"></span>
	<button class="ib ${S.enhance ? "on" : ""}" data-act="enhance" title="${pick("Show the paused frame enhanced", "查看暂停画面增强后的效果")}">${icon("wand-sparkles")}${L("Enhance", "增强")}</button>
	${S.enhance ? `<button class="ib" title="${pick("Hold to see the original", "按住查看原画面")}">${icon("columns-2")}${L("Compare", "对比")}</button>` : ""}
	<button class="ib" title="${pick("Full-screen preview (F)", "全屏预览（F）")}">${icon("maximize")}</button>
	<span class="lbl">${L("Preview", "预览")}</span>
	${`<div class="seg">${[
		["Full", "完整"],
		["Half", "一半"],
		["Quarter", "四分之一"],
	]
		.map(
			(o, i) =>
				`<button class="${S.quality === i ? "on" : ""}" data-act="quality" data-v="${i}">${L(o[0], o[1])}</button>`,
		)
		.join("")}</div>`}
</div>`;
const shapeLayer = () => {
	if (!S.shown.has("shape")) return "";
	const on = S.sel?.track === "shape" ? S.sel.i : null;
	const handle = (x, y) =>
		`<rect class="handle" x="${x - 3}" y="${y - 3}" width="6" height="6"/>`;
	return `<svg class="shapes" viewBox="0 0 320 180" aria-hidden="true">
		<path class="ink" d="M214 40 181 55.6"/><path class="ink solid" d="M176 58l10.7-.7-3.4-7.2z"/>
		<circle class="ink solid" cx="232" cy="32" r="9"/><text x="232" y="35.5">1</text>
		${on === 0 ? handle(214, 40) + handle(176, 58) : ""}
		${on === 1 ? `<rect class="box" x="223" y="23" width="18" height="18"/>${handle(223, 23)}${handle(241, 23)}${handle(223, 41)}${handle(241, 41)}` : ""}
	</svg>`;
};
const AO_STYLES = O(["Bars", "柱状"], ["Wave", "波形"], ["Circle", "圆环"]);
const AO_SIZES = O(["Small", "小"], ["Medium", "中"], ["Large", "大"]);
const aoVisual = () => {
	const style = S.v.aoStyle ?? 0;
	const scale = [0.5, 0.75, 1][S.v.aoSize ?? 1];
	const levels = [38, 62, 84, 55, 96, 70, 44, 78, 58, 90, 48, 66, 34, 72, 52];
	if (style === 2)
		return `<div class="ao-vis"><span class="ao-ring" style="width:${46 * scale}cqh;height:${46 * scale}cqh"></span></div>`;
	return `<div class="ao-vis ${style === 1 ? "wave" : ""}" style="height:${60 * scale}%">${levels.map((level) => `<i style="height:${level}%"></i>`).join("")}</div>`;
};
const audioOnlyCanvas = () =>
	S.v.aoVis
		? `<div class="canvas" id="canvas">${aoVisual()}<div class="cap-line">${L("Now open the library", "现在打开资源库")}</div></div>`
		: `<div class="ao-card">${icon("volume-2", "lg")}<h4>${L("Audio only", "仅音频")}</h4><p>${L("This recording has no video.", "这段录制没有视频。")}</p><div class="acts"><button class="btn" data-act="export">${L("Export audio", "导出音频")}</button><button class="line-btn" data-act="ao-vis">${L("Add visuals", "添加视觉效果")}</button></div></div>`;
const capAt = () => {
	const list = laneList(TRACKS.find((t) => t.id === "captions"));
	const at = list.findIndex((seg) => seg.s <= S.t && S.t < seg.e);
	if (at >= 0) return at;
	const next = list.findIndex((seg) => seg.s > S.t);
	return next >= 0 ? next : 0;
};
const capPlace = () => {
	const manual = (S.v.capPos ?? 5) === 0;
	const size = S.v.capSize ?? 24;
	const font = `font-size:calc(3.2cqh * ${size / 24});`;
	if (manual)
		return `${font}left:${S.v.capX ?? 50}%;top:${S.v.capY ?? 85}%;bottom:auto;transform:translate(-50%,-50%);`;
	const slot = (S.v.capPos ?? 5) - 1;
	const col = slot % 3;
	const top = slot < 3;
	const x = ["6%", "50%", "94%"][col];
	const shift = ["0", "-50%", "-100%"][col];
	return `${font}left:${x};${top ? "top:8%;bottom:auto;" : "bottom:8%;"}transform:translateX(${shift});`;
};
const capLine = () => {
	if (!S.shown.has("captions") || (S.tx.empty && !S.manual.length)) return "";
	const live = S.view !== "export";
	const picked = live && S.sel?.track === "captions";
	const handles = picked
		? ["tl", "tr", "bl", "br"]
				.map((h) => `<i class="h ${h}" data-h="${h}"></i>`)
				.join("")
		: "";
	return `<div class="cap-line ${picked ? "sel" : ""}" data-cap="${capPreset(liveGet)}" ${live ? `data-act="cap-select"` : ""} style="${capPlace()}">${L("Now open the library", "现在打开资源库")}${handles}</div>`;
};
const maskLayer = () => {
	if (S.view === "export" || S.sel?.track !== "mask") return "";
	const style = S.v.mE ?? 2;
	return `<div class="mask-box ${["blur", "pixel", "solid"][style]}"><i class="h tl"></i><i class="h tr"></i><i class="h bl"></i><i class="h br"></i></div>`;
};
const blankCanvas = () => {
	const text = S.shown.has("text")
		? `<div class="blank-title">${L("Product demo", "Product demo")}</div>`
		: "";
	const image = S.shown.has("image")
		? `<div class="blank-image">${icon("image", "lg")}</div>`
		: "";
	return `<div class="canvas" id="canvas">${vtOn() ? vtLayer(S.vt, "vt", true) : ""}${image}${text}</div>`;
};
const canvas = () => {
	if (S.audioOnly) return audioOnlyCanvas();
	if (S.blank && !S.bc.length) return blankCanvas();
	return `<div class="canvas ${S.shapeTool === null ? "" : "draw"}" id="canvas">${vtOn() ? vtLayer(S.vt, "vt", true) : `<div class="screen">${scene}<i class="fr"></i></div>`}${S.blank ? "" : '<div class="bubble"></div>'}${shapeLayer()}${maskLayer()}${capLine()}</div>`;
};
const stage = () => `<div class="stage">${canvas()}</div>`;
const bgFill = (get) =>
	get("bgKind", 4) === 3
		? get("c1", "#1F3FD8")
		: `linear-gradient(135deg,${get("c1", "#1F3FD8")},${get("c2", "#C98FA7")})`;
const inkOn = (hex) => {
	const n = Number.parseInt(hex.slice(1), 16);
	const lum =
		(0.299 * (n >> 16) + 0.587 * ((n >> 8) & 255) + 0.114 * (n & 255)) / 255;
	return lum > 0.6 ? "#1E1F24" : "#FFFFFF";
};
const previewVars = (get, scale = 1) => ({
	"--ink": get("bgKind", 4) === 3 ? inkOn(get("c1", "#1F3FD8")) : "#FFFFFF",
	"--bg-fill": bgFill(get),
	"--pad": `${get("padding", 10) * 0.9}${get("padStyle", 0) === 1 ? "cqh" : "%"}`,
	"--round": `${get("rounding", 8) * 0.5 * scale}px`,
	"--shadow": get("shadow", 74) / 200,
	"--edge": get("border", false) ? "1px solid rgb(128 128 128 / 0.55)" : "none",
});
const capPreset = (get) => (get("capPreset", 5) === 5 ? "soft" : "plain");
const lookGet = (look) => (k, d) => look.v[k] ?? d;
const liveGet = (k, d) =>
	(S.hoverLook === null ? undefined : LOOKS[S.hoverLook].v[k]) ?? S.v[k] ?? d;
const applyPreview = (root = document) => {
	const canvases = root.querySelectorAll(".canvas:not(.look-prev)");
	for (const node of canvases) {
		for (const [name, value] of Object.entries(previewVars(liveGet)))
			node.style.setProperty(name, value);
		node.style.setProperty("--cam", `${(S.v.camSize ?? 30) * 0.55}%`);
		node.dataset.frame = liveGet("frame", 0);
		const bubble = node.querySelector(".bubble");
		if (bubble) bubble.hidden = Boolean(S.v.camHide);
		const cap = node.querySelector(".cap-line");
		if (cap) cap.dataset.cap = capPreset(liveGet);
	}
	vtApply();
};

const transport = () => `<div class="transport">
	<span class="clock grow"><b id="clock">${fmt(S.t)}</b> / ${fmt(TOTAL)}</span>
	<span class="mid">
		<button class="ib" data-act="seek" data-v="0" title="${pick("Jump to start", "跳到开头")}">${icon("skip-back")}</button>
		<button class="play" data-act="play" title="Space">${icon(S.playing ? "pause" : "play")}</button>
		<button class="ib" data-act="seek" data-v="${TOTAL}" title="${pick("Jump to end", "跳到结尾")}">${icon("skip-forward")}</button>
	</span>
	<span class="grow end"><button class="ib speed ${S.menu === "speed" || S.speed !== 2 ? "on" : ""}" data-act="menu" data-m="speed" title="${pick("Preview speed", "预览速度")}  &lt; &gt;">${SPEEDS[S.speed]}</button></span>
</div>`;
const tlSlateTools = () => `<div class="tl-tools">
	<button class="ib ${S.menu === "tracks" ? "on" : ""}" data-act="menu" data-m="tracks">${icon("plus")}${L("Add track", "添加轨道")}</button>
</div>`;
const tlTools = () => `<div class="tl-tools">
	<button class="ib ${S.split ? "on" : ""}" data-act="split" title="S">${icon("scissors")}${S.split ? L("Done splitting", "完成分割") : L("Split", "分割")}</button>
	<button class="ib" data-act="delete-sel" title="Delete" ${S.sel ? "" : "disabled"}>${icon("trash")}${L("Delete", "删除")}</button>
	<span class="sep"></span>
	<button class="ib ${S.menu === "tracks" ? "on" : ""}" data-act="menu" data-m="tracks">${icon("plus")}${L("Add track", "添加轨道")}</button>
	<button class="ib ${S.menu === "marks" ? "on" : ""}" data-act="menu" data-m="marks" title="M">${icon("flag")}${L(`Chapter marks · ${chapters().length}`, `章节标记 · ${chapters().length}`)}</button>
	<span class="grow"></span>
	<button class="ib" data-act="tlzoom" data-v="-1" title="Ctrl −">${icon("zoom-out")}</button>
	<input class="zoomer" type="range" min="1" max="6" step="0.5" value="${S.zoom}" style="--p:${percent(S.zoom, 1, 6)}%" data-range="__zoom" aria-label="${pick("Timeline zoom", "时间轴缩放")}">
	<button class="ib" data-act="tlzoom" data-v="1" title="Ctrl +">${icon("zoom-in")}</button>
</div>`;

const wave = (width = 900) => {
	const bars = [];
	for (let x = 0; x < width; x += 4) {
		const h = 3 + Math.abs(Math.sin(x * 0.037) * Math.cos(x * 0.011)) * 12;
		bars.push(
			`<rect x="${x}" y="${16 - h}" width="2" height="${h}" rx="1" fill="currentColor"/>`,
		);
	}
	return `<svg class="wave" viewBox="0 0 ${width} 16" preserveAspectRatio="none" aria-hidden="true">${bars.join("")}</svg>`;
};
const laneList = (t) =>
	t.id === "video"
		? clips()
		: t.id === "captions" && S.tx.empty
			? S.manual
			: t.segs;
const laneSegs = (t) =>
	t.id === "video" && (S.noClips || (S.blank && !S.bc.length))
		? `<div class="lane-empty">${FE.doodle("TICK", { width: 22, still: true })}${L("No clips yet", "还没有片段")}</div>`
		: t.id === "keyboard" && S.keysEmpty
			? `<div class="lane-empty"><span title="${pick("Turns the key presses saved with this recording into segments", "把这段录制保存的按键变成片段")}">${L("Keys pressed in this recording appear here", "这段录制里按下的键会出现在这里")}</span><button class="lane-gen" data-act="keys-gen" ${S.keysGen ? "disabled" : ""}>${S.keysGen ? L("Generating…", "正在生成…") : L("Generate keyboard segments", "生成按键片段")}</button><button class="lane-gen" data-act="keys-add" ${S.keysGen ? "disabled" : ""}>${L("Add keys", "添加按键")}</button></div>`
			: t.id === "captions" && S.tx.empty && S.manual.length === 0
				? `<button class="lane-empty lane-add" data-act="tx-add">${icon("plus")}${L("Add caption at playhead", "在播放头处添加字幕")}</button>`
				: laneList(t)
						.map((seg, i) => {
							const on = S.sel && S.sel.track === t.id && S.sel.i === i;
							const tiny = (seg.e - seg.s) / TOTAL < 0.03;
							const fill = TRACK_FILL[t.id]
								? `background:var(--track-${TRACK_FILL[t.id]});color:var(--white);`
								: "";
							const clip = t.id === "video";
							const body = clip
								? `<span class="strip"></span><span class="strip-wave">${wave()}</span><b class="chip">${L(seg.l[0], seg.l[1])}${eqPreset() ? icon("sliders-horizontal") : ""}</b>`
								: `${t.id === "audio" ? wave() : ""}<b>${seg.l[0] ? L(seg.l[0], seg.l[1]) : ""}</b>`;
							return `<button class="seg-b ${on ? "on" : ""} ${tiny ? "tiny" : ""} ${clip ? "clip" : ""}" data-act="select" data-track="${t.id}" data-i="${i}" style="${fill}left:${(seg.s / TOTAL) * 100}%;width:calc(${((seg.e - seg.s) / TOTAL) * 100}% - 1px)">${body}</button>`;
						})
						.join("") +
					(t.id === "video" && !S.blank
						? [1, 2]
								.map((i) => {
									const left = `left:${(clipSegs[i].s / TOTAL) * 100}%`;
									return S.trs[i]
										? `<button class="tr-mark ${S.menu === "transition" && S.trAt === i ? "on" : ""}" data-act="tr" data-i="${i}" style="${left}" title="${pick(...TRANSITIONS[S.trs[i].kind])}"></button>`
										: `<button class="tr-add" data-act="tr" data-i="${i}" style="${left}" title="${pick("Add transition", "添加转场")}">${icon("plus")}</button>`;
								})
								.join("")
						: "");
const TRACK_FILL = {
	zoom: "zoom",
	captions: "text",
	text: "text",
	audio: "audio",
	keyboard: "input",
	shape: "input",
	style: "style",
	image: "input",
	mask: "mask",
	shot: "shot",
	scene: "scene",
};
const AO_TABS = ["background", "audio", "captions"];
const AO_LANES = ["video", "captions", "text", "audio", "image"];
const trackList = () => {
	return TRACKS.filter(
		(t) => S.shown.has(t.id) && (!S.audioOnly || AO_LANES.includes(t.id)),
	);
};
const vtClipLane = (k) => {
	const list = S.vt.tracks[k].clips;
	if (!list.length)
		return `<button class="lane-empty lane-add" data-act="menu" data-m="vtadd" data-k="${k}" data-where="lane">${icon("plus")}${L("Add clip", "添加片段")}</button>`;
	return list
		.map((c, i) => {
			const on = S.sel?.track === "vtclip" && S.sel.k === k && S.sel.i === i;
			const muted =
				(S.v[`vtCMute${k}_${i}`] ?? true) || (S.v[`vtMute${k}`] ?? true);
			return `<button class="seg-b clip ${on ? "on" : ""}" data-act="select" data-track="vtclip" data-k="${k}" data-i="${i}" style="left:${(c.s / TOTAL) * 100}%;width:calc(${((c.e - c.s) / TOTAL) * 100}% - 1px)"><span class="strip"></span><span class="strip-wave">${wave()}</span><b class="chip">${L(c.l[0], c.l[1])}${muted ? icon("volume-x") : ""}</b></button>`;
		})
		.join("");
};
const vtLayoutLane = () =>
	(S.vt.layouts.length
		? ""
		: `<span class="lane-empty">${L("Project layout: ", "项目布局：")}${vtLayName(S.vt.proj)}</span>`) +
	S.vt.layouts
		.map((x, i) => {
			const on = S.sel?.track === "vtlay" && S.sel.i === i;
			const edge = (k) =>
				`<i class="blend ${k}" style="width:${6 + (S.v[k === "in" ? "vtI" : "vtO"] ?? 0.3) * 10}px"></i>`;
			return `<button class="seg-b lay ${on ? "on" : ""}" data-act="select" data-track="vtlay" data-i="${i}" style="background:var(--track-scene);color:var(--white);left:${(x.s / TOTAL) * 100}%;width:calc(${((x.e - x.s) / TOTAL) * 100}% - 1px)">${edge("in")}<b>${vtLayName(x)}</b>${edge("out")}</button>`;
		})
		.join("");
const vtRows = () =>
	S.vt.tracks
		.map((_, k) => {
			const on =
				(S.sel?.track === "vtrack" && S.sel.i === k) ||
				(S.menu === "vtrack" && S.menuK === k);
			return `<div class="tl-row mid vt-row"><div class="gutter gbtn ${on ? "on" : ""}" data-act="select" data-track="vtrack" data-i="${k}" title="${pick("Video track", "视频轨")}">${icon("clapperboard")}<span>${vtName(String(k))}</span><button class="gchev" data-act="menu" data-m="vtrack" data-k="${k}" data-where="row" aria-label="${pick("Track menu", "轨道菜单")}" title="${pick("Track menu", "轨道菜单")}">${icon("chevron-down")}</button></div><div class="lane" data-act="lane">${vtClipLane(k)}</div></div>`;
		})
		.join("") +
	`<div class="tl-row lay-row"><div class="gutter gbtn ${S.sel?.track === "layproj" ? "on" : ""}" data-act="select" data-track="layproj" data-i="0" title="${pick("Project layout: used where no segment covers a time", "项目布局：没有布局段覆盖的时间用它")}">${icon("layout-grid")}<span>${L("Layout", "布局")}</span></div><div class="lane" data-act="lay-add" title="${pick("Click to add a layout", "点击添加布局")}">${vtLayoutLane()}</div></div>`;
const CHAPTER_MARKS = [0.2, 0.55, 0.8].map((share) =>
	Math.round(TOTAL * share),
);
const chapters = () => (S.blank ? [] : CHAPTER_MARKS);
const timeline = (height) => {
	const marks = [];
	for (let s = 0; s <= TOTAL; s += S.zoom >= 3 ? 10 : 30) marks.push(s);
	const rows = (slateOn() ? [] : trackList())
		.map(
			(t) =>
				`<div class="tl-row ${t.big ? "big" : ""} ${t.id === "audio" ? "mid" : ""}"><span class="gutter">${icon(S.audioOnly && t.id === "video" ? "mic" : t.icon)}${S.audioOnly && t.id === "video" ? L("Recording", "录音") : L(t.en, t.zh)}</span><div class="lane" data-act="lane">${laneSegs(t)}</div></div>${t.id === "video" && vtOn() ? vtRows() : ""}`,
		)
		.join("");
	return `<div class="timeline ${S.split ? "split" : ""}" style="height:${height}px">
		${slateOn() ? tlSlateTools() : tlTools()}
		<div class="tl-scroll" id="tl-scroll"><div class="tl-inner" id="tl-inner" style="width:${S.zoom * 100}%">
			<div class="tl-row ruler"><span class="gutter"></span><div class="lane" data-act="lane">${marks.map((s) => `<span class="tick" style="left:${(s / TOTAL) * 100}%">${fmt(s)}</span>`).join("")}${
				slateOn()
					? ""
					: chapters()
							.map(
								(s) =>
									`<i class="chapter-mark" style="left:${(s / TOTAL) * 100}%"></i>`,
							)
							.join("")
			}</div></div>
			${rows}
			${slateOn() ? "" : '<i class="playhead" id="playhead"></i>'}
		</div></div>
	</div>`;
};
const placePlayhead = () => {
	vtApply();
	const inner = document.getElementById("tl-inner");
	const head = document.getElementById("playhead");
	if (!inner || !head) return;
	head.style.left = `calc(96px + (100% - 108px) * ${S.t / TOTAL})`;
	const clock = document.getElementById("clock");
	if (clock) clock.textContent = fmt(S.t);
};

const rail = () =>
	`<div class="rail left icons">${[
		"background",
		"screen",
		"camera",
		"audio",
		"cursor",
		"keyboard",
		"captions",
	]
		.filter((id) => !S.audioOnly || AO_TABS.includes(id))
		.map((id) => {
			const tab = TABS[id];
			return `<button class="${!inspected() && S.tab === id ? "on" : ""}" data-act="tab" data-v="${id}" title="${pick(tab.en, tab.zh)}" aria-label="${pick(tab.en, tab.zh)}">${icon(tab.icon)}</button>`;
		})
		.join("")}</div>`;
const SLATE_ROWS = [
	["text", "Add text", "添加文字", "Titles and callouts", "标题和标注"],
	[
		"audio",
		"Add music",
		"添加音乐",
		"From the library or a file",
		"来自音乐库或文件",
	],
	[
		"image",
		"Add an image",
		"添加图片",
		"Logos, screenshots, overlays",
		"标志、截图、叠加图",
	],
];
const slateNote = () =>
	S.slateState === "unsupported"
		? `<p class="slate-note" role="status">${icon("info")}${L("Drop a video, image or sound file to add it", "拖入视频、图片或声音文件来添加")}</p>`
		: S.slateState === "sound"
			? `<p class="slate-note warn" role="status">${icon("triangle-alert")}${L("Couldn't add that sound file. Try another file.", "无法添加这个声音文件。换一个文件再试。")}</p>`
			: "";
const slate = (
	out = false,
) => `<div class="slate ${S.slateState === "drag" ? "over" : ""} ${out ? "out" : ""}" id="${out ? "slate-out" : "slate"}">
	<div class="slate-in">
		<h3>${L("Start your video", "开始制作视频")}</h3>
		<p>${L("Pick something to add, or drop files here.", "选一项添加，或把文件拖到这里。")}</p>
		<div class="menu-anchor lead"><button class="btn primary ${S.menu === "addclips" || S.menu === "recpick" ? "on" : ""}" data-act="menu" data-m="addclips">${icon("plus")}${L("Add clips", "添加片段")}</button>${addClipsMenu()}</div>
		<div class="slate-list"><button class="slate-row" data-act="vt-start"><span class="tt" style="background:var(--track-scene)">${icon("columns-2")}</span><span class="grow"><b>${L("Compare clips", "对比片段")}</b><small>${L("Two clips side by side", "两个片段并排")}</small></span></button>${SLATE_ROWS.map(
			([id, en, zh, dEn, dZh]) => {
				const t = TRACKS.find((x) => x.id === id);
				return `<button class="slate-row" data-act="add" data-v="${id}"><span class="tt" style="background:var(--track-${TRACK_FILL[id]})">${icon(t.icon)}</span><span class="grow"><b>${L(en, zh)}</b><small>${L(dEn, dZh)}</small></span></button>`;
			},
		).join("")}</div>
		${slateNote()}
	</div>
</div>`;
const layout = () => {
	if (slateOn())
		return `<div class="ed-body"><div class="col">
	<div class="row-top"><div class="player">${slate()}</div></div>
	<div class="grip"></div>${timeline(260)}
</div></div>`;
	return `<div class="ed-body ${S.ease ? "ease" : ""}"><div class="col">
	<div class="row-top">
		<div class="player">${S.ghost ? slate(true) : ""}${toolbar()}${stage()}${transport()}</div>
		${side()}
	</div>
	<div class="grip"></div>${timeline(260)}
</div></div>`;
};

const optGroup = (key, titleEn, titleZh, opts, disabled = []) =>
	`<h5>${L(titleEn, titleZh)}</h5><div class="opts">${opts
		.map((o, i) =>
			disabled.includes(i)
				? ""
				: `<button class="${S.ex[key] === i ? "on" : ""}" data-act="ex" data-k="${key}" data-v="${i}">${L(o[0], o[1])}</button>`,
		)
		.join("")}</div>`;
const EX_FORMATS = [
	["MP4", "MP4"],
	["GIF", "GIF"],
	["Tracks", "分轨"],
	["Audio", "音频"],
];
const EX_TRACKS = [
	["screen", "monitor", "Screen", "屏幕", "MP4 · 1920×1080"],
	["camera", "webcam", "Camera", "摄像头", "MP4 · 1280×720"],
	["mic", "mic", "Microphone", "麦克风", "WAV · 48 kHz"],
	["system", "volume-2", "System audio", "系统声音", "WAV · 48 kHz"],
];
const exTrackCount = () => EX_TRACKS.filter(([k]) => S.ex.tracks[k]).length;
const exHidden = () => (S.audioOnly ? (S.v.aoVis ? [2] : [0, 1, 2]) : []);
const exportOtherForm = () => {
	const tracks = S.ex.format === 2;
	const rows = tracks
		? `<h5 title="${pick("Each track follows your cuts and speed, without background or effects.", "每条轨道跟随你的剪辑和速度，不带背景和效果。")}">${L("Tracks", "轨道")}</h5>${EX_TRACKS.map(([k, ic, en, zh, detail]) => `<div class="row-sw">${icon(ic)}<span class="grow">${L(en, zh)}</span><em class="tnum">${detail}</em><button class="switch ${S.ex.tracks[k] ? "on" : ""}" data-act="extrack" data-k="${k}" aria-label="${pick(en, zh)}"></button></div>`).join("")}`
		: `${optGroup("atype", "File type", "文件类型", [
				["MP3", "MP3"],
				["WAV", "WAV"],
			])}<p class="note">${S.ex.atype === 0 ? L("Small and plays everywhere. 192 kb/s stereo.", "文件小，到处都能播放。192 kb/s 立体声。") : L("Lossless 16-bit, 48 kHz. Best for more editing.", "无损 16 位，48 kHz。适合继续编辑。")}</p>`;
	return `<div class="ex-form">${optGroup("format", "Format", "格式", EX_FORMATS, exHidden())}${rows}</div>`;
};
const exportForm = () => {
	if (S.ex.format >= 2) return exportOtherForm();
	const gif = S.ex.format === 1;
	const clip = S.ex.clip === null ? null : clipSegs[S.ex.clip];
	const clipName = clip
		? [
				`${clip.l[0]} · ${fmt(clip.e - clip.s)}`,
				`${clip.l[1]} · ${fmt(clip.e - clip.s)}`,
			]
		: null;
	return `<div class="ex-form">
		${
			clip
				? optGroup("range", "Range", "范围", [
						["Whole video", "整个视频"],
						clipName,
					])
				: ""
		}
		${optGroup("dest", "Destination", "保存到", [
			["File", "文件"],
			["Clipboard", "剪贴板"],
		])}
		${optGroup("format", "Format", "格式", EX_FORMATS, exHidden())}
		${
			gif
				? ""
				: optGroup("codec", "Video codec", "视频编码", [
						["H.264", "H.264"],
						["HEVC", "HEVC"],
						["AV1", "AV1"],
					])
		}
		${gif ? "" : `<p class="note">${S.ex.codec === 0 ? L("Plays almost everywhere.", "几乎到处都能播放。") : S.ex.codec === 1 ? L("Smaller files. Most recent devices play it.", "文件更小，较新的设备都能播放。") : L("Smallest files. Takes longer to encode.", "文件最小，编码更慢。")}</p>`}
		${
			gif
				? optGroup("gres", "Resolution", "分辨率", [
						["480p", "480p"],
						["720p", "720p"],
						["1080p", "1080p"],
					])
				: optGroup("res", "Resolution", "分辨率", [
						["720p", "720p"],
						["1080p", "1080p"],
						["4K", "4K"],
					])
		}
		${
			gif
				? optGroup("gfps", "Frame rate", "帧率", [
						["5", "5"],
						["10", "10"],
						["15", "15"],
						["20", "20"],
						["25", "25"],
						["30", "30"],
					])
				: optGroup("fps", "Frame rate", "帧率", [
						["15", "15"],
						["30", "30"],
						["60", "60"],
					])
		}
		${
			gif
				? optGroup("gquality", "Quality", "画质", [
						["Low", "低"],
						["Medium", "中"],
						["High", "高"],
					])
				: optGroup("quality", "Quality", "画质", [
						["Potato", "土豆"],
						["Web", "网页"],
						["Social", "社交"],
						["Maximum", "最高"],
					])
		}
		${gif ? "" : `<div class="row-sw"><span>${L("Optimize file size", "优化文件大小")}</span><button class="switch ${S.ex.optimize ? "on" : ""}" data-act="ext" data-k="optimize" aria-label="optimize"></button></div>`}
		<div class="row-sw" title="${pick("Sharpens zoomed-in and scaled-down screen content (slower)", "让放大或缩小后的屏幕内容更清晰（较慢）")}"><span>${L("Enhance quality", "增强画质")}</span><button class="switch ${S.ex.enhance ? "on" : ""}" data-act="ext" data-k="enhance" aria-label="${pick("Enhance quality", "增强画质")}"></button></div>
		<div class="grp ${S.ex.adv ? "" : "shut"}" style="margin:6px -14px 0;border-bottom:0;border-top:1px solid var(--border)"><button data-act="ext" data-k="adv">${L("Advanced", "高级")}${icon("chevron-down")}</button>
		${S.ex.adv ? `<div class="grp-body"><div class="row-sw"><span>${L("Export cursor only", "仅导出光标")}</span><button class="switch ${S.ex.cursor ? "on" : ""}" data-act="ext" data-k="cursor" aria-label="cursor"></button></div>${row(sl("bpp", "Bits per pixel", "每像素比特数", 0.02, 0.5, 0.15, "", 0.01))}</div>` : ""}</div>
	</div>`;
};
const stats = (two) => {
	if (S.ex.format === 2) {
		const count = exTrackCount();
		return `<div class="stats ${two ? "two" : ""}">
		<div><small>${L("Duration", "时长")}</small><b>${fmt(TOTAL)}</b></div>
		<div><small>${L("Files", "文件")}</small><b>${count}</b></div>
		<div><small>${L("Estimated size", "预计大小")}</small><b>${count * 38} MB</b></div>
		<div><small>${L("Export time", "导出时间")}</small><b>${count ? "0:50" : "0:00"}</b></div>
	</div>`;
	}
	if (S.ex.format === 3)
		return `<div class="stats two">
		<div><small>${L("Duration", "时长")}</small><b>${fmt(TOTAL)}</b></div>
		<div><small>${L("Estimated size", "预计大小")}</small><b>${S.ex.atype === 0 ? 5 : 41} MB</b></div>
	</div>`;
	const clip =
		S.ex.range === 1 && S.ex.clip !== null ? clipSegs[S.ex.clip] : null;
	const length = clip ? clip.e - clip.s : TOTAL;
	const size =
		([24, 64, 310][S.ex.res] * [0.5, 1, 1.6][S.ex.fps % 3] * length) / TOTAL;
	return `<div class="stats ${two ? "two" : ""}">
		<div><small>${L("Duration", "时长")}</small><b>${fmt(length)}</b></div>
		<div><small>${L("Output", "输出")}</small><b>${["1280 × 720", "1920 × 1080", "3840 × 2160"][S.ex.res]}</b></div>
		<div><small>${L("Estimated size", "预计大小")}</small><b>${Math.round(size)} MB</b></div>
		<div><small>${L("Export time", "导出时间")}</small><b>${(S.ex.enhance ? ["1:05", "1:58", "5:10"] : ["0:40", "1:12", "3:05"])[S.ex.res]}</b></div>
	</div>`;
};
const exportStateBody = () => {
	const still = S.exDrawn;
	S.exDrawn = S.exStage === "done";
	switch (S.exStage) {
		case "progress":
			return `<div class="ex-state"><h4>${L("Rendering video", "正在渲染视频")}</h4><div class="progress"><i id="ex-bar" style="width:${S.exPct ?? 34}%"></i></div><p class="tnum">3,204 / 13,320 ${L("frames", "帧")}</p><div class="acts"><button class="ex-sec" data-act="exst" data-v="cancel">${L("Cancel", "取消")}</button></div></div>`;
		case "cancel":
			return `<div class="ex-state"><h4>${L("Cancel export?", "取消导出？")}</h4><p>${L("The frames rendered so far are discarded.", "已渲染的帧会被丢弃。")}</p><div class="acts"><button class="ex-sec" data-act="exst" data-v="progress">${L("Keep exporting", "继续导出")}</button><button class="btn danger" data-act="exst" data-v="form">${L("Cancel export", "取消导出")}</button></div></div>`;
		case "done":
			return `<div class="ex-state"><span class="done-bar"></span>${FE.doodle("ALL_SET", { width: 72, still })}<h4>${L("Export complete", "导出完成")}</h4><p>${S.ex.format === 2 ? L(`Product demo tracks · ${exTrackCount()} files`, `Product demo 分轨 · ${exTrackCount()} 个文件`) : S.ex.format === 3 ? `Product demo.${S.ex.atype === 0 ? "mp3" : "wav"} · ${S.ex.atype === 0 ? 5 : 41} MB` : "Product demo.mp4 · 64 MB"}</p><div class="acts"><button class="ex-sec" data-act="close-export">${L("Back to editor", "返回编辑器")}</button><button class="ex-cta" style="flex:none;padding:0 14px">${S.ex.format === 2 ? L("Open folder", "打开文件夹") : L("Open file", "打开文件")}</button></div></div>`;
		case "failed":
			return `<div class="ex-state">${icon("triangle-alert", "big bad")}<h4>${L("Couldn't finish the export", "导出没有完成")}</h4><p>${L("The disk is full. Free up some space, then export again.", "磁盘已满。腾出一些空间后再导出。")}</p><div class="acts"><button class="ex-sec">${L("Details", "详情")}</button><button class="ex-sec">${L("Export logs", "导出日志")}</button><button class="ex-cta" style="flex:none;padding:0 14px" data-act="exst" data-v="form">${L("Back to export", "返回导出")}</button></div></div>`;
		default:
			return "";
	}
};
const cta = () => {
	if (S.ex.format === 2)
		return `<div class="ex-foot">${exTrackCount() ? "" : `<p class="note">${L("Choose at least one track.", "至少选一条轨道。")}</p>`}<button class="ex-cta" data-act="exst" data-v="progress" ${exTrackCount() ? "" : "disabled"}>${L("Export tracks", "导出分轨")}</button></div>`;
	if (S.ex.format === 3)
		return `<div class="ex-foot"><button class="ex-cta" data-act="exst" data-v="progress">${L("Export audio", "导出音频")}</button></div>`;
	return `<div class="ex-foot"><button class="ex-cta" data-act="exst" data-v="progress">${S.ex.dest === 0 ? L("Export to file", "导出到文件") : L("Export to clipboard", "导出到剪贴板")}</button></div>`;
};
const exportPage = () => `<div class="ex-page">
	<div class="titlebar"><button class="ib" data-act="close-export">${icon("chevron-left")}${L("Back to editor", "返回编辑器")}</button><b style="font-size:var(--text-body);font-weight:600;margin-left:6px">${L("Export", "导出")}</b><span class="grow"></span><span class="caption">${glyphs.minimize}</span><span class="caption">${glyphs.maximize}</span><span class="caption">${glyphs.close}</span></div>
	<div class="ex-body"><div class="ex-left"><div class="canvas-wrap">${canvas()}</div>${stats(false)}</div>
	<div class="ex-side">${S.exStage === "form" ? exportForm() + cta() : exportStateBody()}</div></div>
</div>`;
const LOOKS = [
	{
		n: ["Smooth Demo", "平滑演示"],
		d: [
			"A drifting color field, gentle zooms and a big, calm cursor.",
			"缓缓流动的色场、柔和缩放和大而平稳的光标。",
		],
		v: {
			bgKind: 5,
			c1: "#4F6BFF",
			c2: "#C98FA7",
			padding: 12,
			rounding: 14,
			shadow: 80,
			frame: 0,
			border: false,
			curStyle: 3,
			curMove: 1,
			curSize: 150,
			capPreset: 5,
		},
	},
	{
		n: ["Mac Native", "原生 Mac"],
		d: ["A macOS window on a Tahoe wallpaper.", "Tahoe 壁纸上的 macOS 窗口。"],
		v: {
			bgKind: 4,
			c1: "#5AA0E8",
			c2: "#E48FB0",
			padding: 9,
			rounding: 10,
			shadow: 85,
			frame: 1,
			border: false,
			curStyle: 3,
			curMove: 1,
			curSize: 100,
			capPreset: 5,
		},
	},
	{
		n: ["Midnight", "午夜"],
		d: ["A deep, dark backdrop with a crisp edge.", "深色背景和清晰的边缘。"],
		v: {
			bgKind: 3,
			c1: "#0B0D14",
			padding: 8,
			rounding: 6,
			shadow: 40,
			frame: 0,
			border: true,
			curStyle: 0,
			curMove: 1,
			curSize: 100,
			capPreset: 4,
		},
	},
	{
		n: ["Minimal", "极简"],
		d: [
			"A quiet off-white canvas and nothing extra.",
			"安静的米白画布，没有多余内容。",
		],
		v: {
			bgKind: 3,
			c1: "#F4F2EC",
			padding: 6,
			rounding: 4,
			shadow: 20,
			frame: 0,
			border: false,
			curStyle: 0,
			curMove: 2,
			curSize: 100,
			capPreset: 4,
		},
	},
	{
		n: ["Launch Day", "发布日"],
		d: [
			"A vivid gradient, snappy zooms and bold captions.",
			"鲜艳的渐变、利落的缩放和醒目的字幕。",
		],
		v: {
			bgKind: 4,
			c1: "#FF4D6D",
			c2: "#FFB020",
			padding: 10,
			rounding: 12,
			shadow: 90,
			frame: 0,
			border: false,
			curStyle: 0,
			curMove: 3,
			curSize: 120,
			capPreset: 3,
		},
	},
	{
		n: ["Tutorial", "教程"],
		d: [
			"Slow, steady zooms and a slow, easy cursor.",
			"缓慢平稳的缩放和从容的光标。",
		],
		v: {
			bgKind: 3,
			c1: "#DCE4F2",
			padding: 10,
			rounding: 8,
			shadow: 55,
			frame: 0,
			border: false,
			curStyle: 0,
			curMove: 0,
			curSize: 130,
			capPreset: 0,
		},
	},
	{
		n: ["Web Product", "网页产品"],
		d: [
			"A browser window for site and app demos.",
			"用于网站和应用演示的浏览器窗口。",
		],
		v: {
			bgKind: 3,
			c1: "#D6DDF5",
			padding: 8,
			rounding: 8,
			shadow: 70,
			frame: 3,
			border: false,
			curStyle: 0,
			curMove: 1,
			curSize: 100,
			capPreset: 5,
		},
	},
	{
		n: ["Retro Desk", "复古桌面"],
		d: ["Warm beige and a flat, quiet frame.", "暖米色和平整安静的边框。"],
		v: {
			bgKind: 3,
			c1: "#E3D5BC",
			padding: 9,
			rounding: 2,
			shadow: 0,
			frame: 0,
			border: true,
			curStyle: 1,
			curMove: 2,
			curSize: 100,
			capPreset: 0,
		},
	},
];
const LOOK_DEFAULTS = {
	bgKind: 4,
	c1: "#1F3FD8",
	c2: "#C98FA7",
	padding: 10,
	rounding: 8,
	shadow: 74,
	frame: 0,
	border: false,
	curStyle: 0,
	curMove: 2,
	curSize: 100,
	capPreset: 5,
};
const wornLook = () =>
	LOOKS.findIndex((look) =>
		Object.entries(look.v).every(
			([k, x]) =>
				(k === "capPreset" && !S.shown.has("captions")) ||
				(k === "c2" && look.v.bgKind === 3) ||
				(S.v[k] ?? LOOK_DEFAULTS[k]) === x,
		),
	);
const lookCard = (look, i, worn) => {
	const vars = Object.entries(previewVars(lookGet(look), 0.13))
		.map(([name, value]) => `${name}:${value}`)
		.join(";");
	return `<button class="look ${worn === i ? "on" : ""}" data-act="look" data-v="${i}" data-look="${i}" title="${pick(look.d[0], look.d[1])}"><span class="canvas look-prev" data-frame="${look.v.frame}" style="${vars}"><span class="screen">${scene}<i class="fr"></i></span></span><span class="look-name">${L(look.n[0], look.n[1])}</span></button>`;
};
const menus = {
	addclips: () => "",
	recpick: () => "",
	vtadd: () =>
		addClipsMenu(
			"vtadd",
			vtMenuAt(
				S.menuAt === "pane"
					? "left:480px;top:305px"
					: "left:128px;bottom:140px",
			),
		),
	vtrec: () =>
		addClipsMenu(
			"vtadd",
			vtMenuAt(
				S.menuAt === "pane"
					? "left:480px;top:305px"
					: "left:128px;bottom:140px",
			),
		),
	vtrack: () =>
		`<div class="pop menu" style="${vtMenuAt("left:12px;bottom:140px", 240)}"><button data-act="menu" data-m="vtadd" data-k="${S.menuK}" data-where="lane">${icon("plus")}<span class="grow">${L("Add clip", "添加片段")}</span></button><hr><button class="danger" data-act="vt-remove" data-k="${S.menuK}">${icon("trash")}<span class="grow">${L("Remove video track", "移除视频轨")}</span></button></div>`,
	capdl: () =>
		`<div class="pop menu" style="right:132px;top:126px;width:220px"><div class="t">${L("Download captions", "下载字幕")}</div><button data-act="cap-save" data-v="srt"><span class="grow">SubRip (.srt)</span></button><button data-act="cap-save" data-v="vtt"><span class="grow">WebVTT (.vtt)</span></button></div>`,
	aspect: () =>
		`<div class="pop menu" style="left:8px;top:84px;width:200px">${aspects.map((a, i) => `<button data-act="aspect" data-v="${i}"><span class="grow">${L(a[0], a[1])}</span>${S.aspect === i ? icon("check") : ""}</button>`).join("")}</div>`,
	snapshot: () =>
		`<div class="pop menu" style="left:190px;top:84px;width:200px"><button data-act="close"><span class="grow">${L("Save to library", "保存到资源库")}</span></button><button data-act="close"><span class="grow">${L("Copy to clipboard", "复制到剪贴板")}</span></button></div>`,
	presets: () => {
		const worn = wornLook();
		return `<div class="pop menu looks-menu" style="right:110px;top:44px;width:384px"><div class="t">${L("Looks", "风格")}</div><div class="looks">${LOOKS.map((look, i) => lookCard(look, i, worn)).join("")}</div><hr><div class="t">${L("Your presets", "我的预设")}</div><button data-act="close"><span class="grow">${L("Default", "默认")}</span>${icon("check")}</button><button data-act="close"><span class="grow">${L("Client demo", "客户演示")}</span>${icon("settings")}</button><hr><button data-act="close">${icon("plus")}${L("Create new preset", "新建预设")}</button></div>`;
	},
	tracks: () =>
		`<div class="pop menu" style="${slateOn() ? "left:8px" : "right:96px"};bottom:264px"><div class="tracks">${S.audioOnly ? "" : `<button data-act="vt-track" title="${pick("Adds one more video track", "再加一条视频轨")}">${icon("clapperboard")}${L("Video track", "视频轨")}</button>`}${TRACKS.filter(
			(t) => t.id !== "video" && t.id !== "zoom",
		)
			.map(
				(t) =>
					`<button class="${S.shown.has(t.id) ? "on" : ""}" data-act="toggle-track" data-v="${t.id}">${icon(t.icon)}${L(t.en, t.zh)}</button>`,
			)
			.join("")}</div></div>`,
	marks: () =>
		`<div class="pop menu marks" style="left:8px;bottom:264px;width:320px"><div class="marks-head"><b>${L("Chapter marks", "章节标记")}</b><button class="ib" data-act="close" title="${pick("Add chapter mark", "添加章节标记")}  M">${icon("plus")}</button></div>${chapters()
			.map(
				(s, i) =>
					`<div class="mark-row"><span class="tnum">${fmt(s)}</span><span class="grow">${i === 0 ? L("Intro", "开场") : L(`Chapter mark ${i + 1}`, `章节标记 ${i + 1}`)}</span><button class="ib" data-act="close" title="${pick("Rename", "重命名")}">${icon("pencil")}</button><button class="ib" data-act="close" title="${pick("Move to playhead", "移到播放头")}">${icon("arrow-left-right")}</button><button class="ib" data-act="close" title="${pick("Delete", "删除")}">${icon("trash")}</button></div>`,
			)
			.join(
				"",
			)}<hr><button data-act="close">${icon("scissors")}<span class="grow">${L("Split at marks", "按标记分割")}</span></button></div>`,
	speed: () =>
		`<div class="pop menu" style="right:394px;bottom:314px;min-width:96px;width:96px">${SPEEDS.map((s, i) => `<button data-act="speed-set" data-v="${i}"><span class="grow tnum">${s}</span>${S.speed === i ? icon("check") : ""}</button>`).join("")}</div>`,
	shapes: () =>
		`<div class="pop menu" style="left:300px;top:84px;width:240px"><div class="tiles">${SHAPES.map((k, i) => `<button class="tile ${S.shapeTool === i ? "on" : ""}" data-act="shape-tool" data-v="${i}">${icon(k[2])}${L(k[0], k[1])}</button>`).join("")}</div></div>`,
	transition: () => {
		const at = S.trAt;
		const left = Math.round(
			Math.min(900, Math.max(8, 96 + 1167 * (clipSegs[at].s / TOTAL) - 162)),
		);
		return `<div class="pop menu" style="left:${left}px;bottom:204px;width:324px">
			<div class="t">${L("Transition", "转场")}</div>
			<div class="tiles four">${TRANSITIONS.map((k, i) => `<button class="tile ${S.trs[at]?.kind === i ? "on" : ""}" data-act="tr-kind" data-v="${i}"><span class="tt k${i}"><i></i><i></i></span>${L(k[0], k[1])}</button>`).join("")}</div>
			<div class="box">${row(sl(`trD${at}`, "Duration", "时长", 0.1, 2, 0.5, " s", 0.05))}</div><hr>
			<button class="danger" data-act="tr-remove">${icon("trash")}${L("Remove transition", "移除转场")}</button>
		</div>`;
	},
	sp: () => {
		const noun = SP_KINDS[S.sp.kind];
		const top = { text: 400, captions: 520 }[S.sp.kind] ?? 196;
		const rows = S.sp.list.length
			? S.sp.list
					.map(
						(p, i) =>
							`<div class="sp-row"><button data-act="sp" data-do="apply" data-v="${i}">${S.sp.on === p ? icon("check") : '<span class="gap"></span>'}<span class="grow">${L(p.n[0], p.n[1])}</span>${S.sp.def === p ? `<span class="badge plain">${L("Default", "默认")}</span>` : ""}</button><button class="more ${S.sp.sub === i ? "on" : ""}" data-act="sp" data-do="sub" data-v="${i}" aria-label="${pick("More", "更多")}">${icon("chevron-right")}</button></div>`,
					)
					.join("")
			: `<p class="note">${L("Style presets you save appear here.", "保存的样式预设会出现在这里。")}</p>`;
		const target = S.sp.sub === null ? null : S.sp.list[S.sp.sub];
		const sub = target
			? `<div class="pop menu" style="right:290px;top:${top + S.sp.sub * 30}px;min-width:208px;width:208px">
				<button data-act="sp" data-do="apply" data-v="${S.sp.sub}">${icon("check")}${L("Apply", "应用")}</button>
				<button data-act="sp" data-do="sub" data-v="${S.sp.sub}">${icon("refresh-cw")}${L("Update style", "更新样式")}</button>
				<button data-act="sp" data-do="default" data-v="${S.sp.sub}">${icon("circle-check")}${S.sp.def === target ? L("Remove as default", "取消默认") : L("Set as default", "设为默认")}</button>
				<button data-act="sp" data-do="move" data-by="-1" data-v="${S.sp.sub}" ${S.sp.sub === 0 ? "disabled" : ""}>${icon("arrow-up")}${L("Move up", "上移")}</button>
				<button data-act="sp" data-do="move" data-by="1" data-v="${S.sp.sub}" ${S.sp.sub === S.sp.list.length - 1 ? "disabled" : ""}>${icon("arrow-down")}${L("Move down", "下移")}</button>
				<button data-act="dialog" data-d="spRename">${icon("pencil")}${L("Rename", "重命名")}</button>
				<button class="danger" data-act="dialog" data-d="spDelete">${icon("trash")}${L("Delete", "删除")}</button>
			</div>`
			: "";
		return `<div class="pop menu" style="right:12px;top:${top}px;width:272px">${rows}<hr>
			${S.sp.kind === "captions" ? "" : `<button data-act="close">${icon("layers")}${L("Apply to all (3)", "应用到全部（3）")}</button>`}
			<button data-act="dialog" data-d="spName">${icon("save")}${L("Save style preset", "保存样式预设")}</button>
			<button data-act="sp" data-do="fresh">${icon(S.sp.fresh ? "check" : "circle-check")}${L(`Use for new ${noun[0]}`, `用于新${noun[1]}`)}</button>
		</div>${sub}`;
	},
	clip: () => {
		const c = clips()[S.menuClip ?? 0];
		return `<div class="pop menu" style="left:300px;bottom:150px;width:300px">
			<div class="t">${L(c.l[0], c.l[1])} · ${fmt(c.e - c.s)}</div>
			<div class="t">${L("Speed", "速度")}</div><div class="speed">${["0.25x", "0.5x", "1x", "1.5x", "2x", "4x", "8x"].map((s) => `<button class="${c.speed === s ? "on" : ""}" data-act="speed" data-v="${s}">${s}</button>`).join("")}</div>
			<div class="t">${L("Audio", "音频")}</div><div class="box">${row(sl("clipVol", "Volume", "音量", 0, 200, 100, "%"))}<div class="seg-row">${[
				["Mute", "静音"],
				["Keep pitch", "保持音调"],
				["Match speed", "跟随速度"],
			]
				.map(
					(o, i) =>
						`<button class="${(S.v.clipAud ?? 1) === i ? "on" : ""}" data-act="set" data-k="clipAud" data-v="${i}">${L(o[0], o[1])}</button>`,
				)
				.join("")}</div></div>
			<div class="t">${L("Cursor", "光标")}</div><div class="box">${row(tg("clipCur", "Hide cursor", "隐藏光标"))}</div><hr>
			<button data-act="voice-eq">${icon("sliders-horizontal")}<span class="grow">${L("Voice EQ", "人声 EQ")}</span><em>${L(...EQ_PRESETS[eqPreset()])}</em>${icon("chevron-right")}</button>
			${
				S.menuClip
					? `<button data-act="tr" data-i="${S.menuClip}"><span class="tr-glyph"></span><span class="grow">${L("Transition", "转场")}</span><em>${S.trs[S.menuClip] ? L(...TRANSITIONS[S.trs[S.menuClip].kind]) : L("None", "无")}</em>${icon("chevron-right")}</button>`
					: ""
			}<hr>
			<button data-act="close">${icon("scissors")}<span class="grow">${L("Split at playhead", "在播放头处分割")}</span><span class="kbd">C</span></button>
			<button data-act="close">${L("Merge with previous clip", "与上一片段合并")}</button>
			<button data-act="close">${L("Merge with next clip", "与下一片段合并")}</button>
			<button data-act="close">${icon("arrow-up")}${L("Move clip up", "上移片段")}</button>
			<button data-act="close">${icon("arrow-down")}${L("Move clip down", "下移片段")}</button>
			<button data-act="close">${icon("pencil")}${L("Rename clip", "重命名片段")}</button>
			<button data-act="export-clip">${icon("download")}${L("Export this clip…", "导出这个片段…")}</button>
			<button class="danger" data-act="close">${icon("trash")}<span class="grow">${L("Delete before playhead", "删除播放头之前的部分")}</span><span class="kbd">Q</span></button>
			<button class="danger" data-act="close">${icon("trash")}<span class="grow">${L("Delete after playhead", "删除播放头之后的部分")}</span><span class="kbd">W</span></button>
			<button class="danger" data-act="close">${icon("trash")}<span class="grow">${L("Delete clip", "删除片段")}</span><span class="kbd">Del</span></button>
		</div>`;
	},
};
const dialogs = {
	delete: () =>
		`<div class="scrim"><div class="dialog"><h3>${L("Delete recording?", "删除录制？")}</h3><p>${L("It goes to the Recycle Bin. Exports stay where they are.", "它会进入回收站，导出的文件不受影响。")}</p><div class="actions"><button class="btn" data-act="close">${L("Keep", "保留")}</button><button class="btn danger" data-act="close">${L("Delete recording", "删除录制")}</button></div></div></div>`,
	spName: (title = ["Save style preset", "保存样式预设"]) =>
		`<div class="scrim"><div class="dialog"><h3>${L(...title)}</h3><div class="input"><input value="${pick("My style", "我的样式")}" aria-label="${pick("Name", "名称")}"></div><div class="actions"><button class="btn" data-act="close">${L("Cancel", "取消")}</button><button class="btn primary" data-act="close">${L("Save", "保存")}</button></div></div></div>`,
	spRename: () => dialogs.spName(["Rename style preset", "重命名样式预设"]),
	spDelete: () =>
		`<div class="scrim"><div class="dialog"><h3>${L("Delete style preset?", "删除样式预设？")}</h3><p>${L("Items that use this style keep it. This can't be undone.", "已使用这个样式的内容会保留它。删除后无法恢复。")}</p><div class="actions"><button class="btn" data-act="close">${L("Cancel", "取消")}</button><button class="btn danger" data-act="sp" data-do="delete">${L("Delete style preset", "删除样式预设")}</button></div></div></div>`,
	crop: () =>
		`<div class="scrim"><div class="dialog" style="width:560px"><h3>${L("Crop", "裁剪")}</h3><div class="thumb">${scene}</div><div class="crop-stage">${["Free", "1:1", "2:1", "3:2", "4:3", "9:16", "16:9", "16:10", "21:9"].map((r, i) => `<span class="tag ${i === 0 ? "on" : ""}">${r === "Free" ? L("Free", "自由") : r}</span>`).join("")}</div><div class="actions"><button class="btn" data-act="close">${L("Cancel", "取消")}</button><button class="btn primary" data-act="close">${L("Save", "保存")}</button></div></div></div>`,
};

const renderViewRow = () => {
	const stateOpts = [
		["form", "Options", "选项"],
		["progress", "Progress", "进度"],
		["cancel", "Cancel", "取消"],
		["done", "Done", "完成"],
		["failed", "Failed", "失败"],
	];
	document.getElementById("view-row").innerHTML = `
		<div class="seg">${[
			["fit", "Whole window", "整窗"],
			["stacked", "Phone detail", "手机细看"],
		]
			.map(
				([v, en, zh]) =>
					`<button class="${display() === v ? "on" : ""}" data-pact="display" data-v="${v}">${L(en, zh)}</button>`,
			)
			.join("")}</div>
		${
			S.view === "export"
				? ""
				: `<div class="seg">${[
						["screen", "Screen recording", "屏幕录制"],
						["audio", "Audio only", "仅音频"],
						["blank", "Blank project", "空白项目"],
					]
						.map(
							([v, en, zh]) =>
								`<button class="${(S.audioOnly ? "audio" : S.blank ? "blank" : "screen") === v ? "on" : ""}" data-pact="kind" data-v="${v}">${L(en, zh)}</button>`,
						)
						.join("")}</div>`
		}
		${
			S.view === "export" || !S.blank
				? ""
				: `<div class="seg">${[
						["idle", "Slate", "起始页"],
						["drag", "Dragging files", "拖入文件"],
						["unsupported", "Unsupported file", "不支持的文件"],
						["sound", "Sound failed", "声音失败"],
						["edited", "After the first edit", "第一次编辑之后"],
					]
						.map(
							([v, en, zh]) =>
								`<button class="${(S.slate ? S.slateState : "edited") === v ? "on" : ""}" data-pact="slate" data-v="${v}">${L(en, zh)}</button>`,
						)
						.join("")}</div>`
		}
		${
			S.view === "export" || S.blank
				? ""
				: `<div class="seg">${[
						[false, "With clips", "有片段"],
						[true, "No clips yet", "还没有片段"],
					]
						.map(
							([v, en, zh]) =>
								`<button class="${S.noClips === v ? "on" : ""}" data-pact="clips" data-v="${v}">${L(en, zh)}</button>`,
						)
						.join("")}</div>`
		}
		${
			S.view === "export" || S.audioOnly || slateOn()
				? ""
				: `<div class="seg">${[
						["off", "No video track", "没有视频轨"],
						["empty", "Empty video track", "视频轨为空"],
						["1", "1 video track", "1 条视频轨"],
						["2", "2 video tracks", "2 条视频轨"],
						["3", "3 video tracks", "3 条视频轨"],
					]
						.map(
							([v, en, zh]) =>
								`<button class="${(S.vt ? (S.vt.tracks.some((x) => x.clips.length) ? String(S.vt.tracks.length) : "empty") : "off") === v ? "on" : ""}" data-pact="vt" data-v="${v}">${L(en, zh)}</button>`,
						)
						.join("")}</div>`
		}
		${
			S.view === "export" || S.audioOnly || S.blank
				? ""
				: `<div class="seg">${[
						[false, "Keyboard segments", "有按键片段"],
						[true, "Keys not generated", "按键未生成"],
					]
						.map(
							([v, en, zh]) =>
								`<button class="${S.keysEmpty === v ? "on" : ""}" data-pact="keys-empty" data-v="${v}">${L(en, zh)}</button>`,
						)
						.join("")}</div>`
		}
		${
			S.view !== "export" &&
			((S.side === "style" && S.tab === "captions" && !inspected()) ||
				S.side === "transcript") &&
			!S.tx.empty
				? `<div class="seg">${[
						[true, "Captions on", "字幕已开启"],
						[false, "Captions off", "字幕未开启"],
					]
						.map(
							([v, en, zh]) =>
								`<button class="${S.shown.has("captions") === v ? "on" : ""}" data-pact="cap-shown" data-v="${v}">${L(en, zh)}</button>`,
						)
						.join("")}</div>`
				: ""
		}
		${
			S.view !== "export" && S.side === "transcript" && !inspected()
				? `<div class="seg">${[
						[false, "Transcribed", "已转写"],
						[true, "No transcript yet", "还没有转写"],
					]
						.map(
							([v, en, zh]) =>
								`<button class="${S.tx.empty === v ? "on" : ""}" data-pact="tx-empty" data-v="${v}">${L(en, zh)}</button>`,
						)
						.join("")}</div>`
				: ""
		}
		${S.view === "export" ? `<div class="seg">${stateOpts.map(([v, en, zh]) => `<button class="${S.exStage === v ? "on" : ""}" data-pact="exst" data-v="${v}">${L(en, zh)}</button>`).join("")}</div>` : ""}`;
};
const fit = () => {
	const wrap = document.getElementById("ed-fit");
	const ed = document.getElementById("ed");
	const stageEl = document.getElementById("stage");
	if (!wrap || !ed || display() === "stacked") return;
	const scale = Math.min(1, stageEl.clientWidth / 1300);
	ed.style.transform = `scale(${scale})`;
	ed.style.transformOrigin = "top left";
	wrap.style.width = `${1275 * scale}px`;
	wrap.style.height = `${800 * scale}px`;
};
const render = () => {
	S.hoverLook = null;
	const prior = document.getElementById("panel-body")?.scrollTop ?? 0;
	const priorTl = document.getElementById("tl-scroll")?.scrollTop ?? 0;
	const stacked = display() === "stacked";
	document.getElementById("stage").innerHTML =
		`<div class="ed-fit" id="ed-fit"><div class="ed ${stacked ? "stacked" : ""} ${S.audioOnly ? "ao" : ""}" id="ed">
		${titlebar()}${layout()}
		${S.view === "export" ? exportPage() : ""}
		${S.menu ? menus[S.menu]() : ""}
		${S.dialog ? dialogs[S.dialog]() : ""}
	</div></div>`;
	S.ghost = false;
	S.ease = false;
	const panelNode = document.getElementById("panel-body");
	if (panelNode) panelNode.scrollTop = prior;
	if (panelNode && S.scrollTo) {
		const head = panelNode.querySelector(`[data-g="${S.scrollTo}"]`);
		if (head)
			panelNode.scrollTop =
				head.getBoundingClientRect().top -
				panelNode.getBoundingClientRect().top +
				panelNode.scrollTop -
				4;
		S.scrollTo = null;
	}
	const tl = document.getElementById("tl-scroll");
	if (tl) tl.scrollTop = priorTl;
	applyPreview();
	placePlayhead();
	renderViewRow();
	fit();
	const root = document.documentElement;
	root.dataset.lang = FE.state.lang;
};

const endSlate = () => {
	S.slate = false;
	S.slateState = "idle";
	S.ghost = true;
	S.ease = true;
};
const addCanvas = () => {
	const last = S.bc.at(-1);
	const n = S.bc.length + 1;
	const from = last ? last.e : 0;
	S.bc.push({
		s: from,
		e: Math.min(TOTAL, from + (last ? 40 : 72)),
		l: last ? [`Clip ${n}`, `片段 ${n}`] : ["Canvas", "画布"],
		speed: "1x",
	});
};
const addItem = (kind) => {
	const first = slateOn();
	if (kind === "clip") {
		if (S.blank) addCanvas();
	} else {
		S.shown.add(kind);
		S.sel = { track: kind, i: 0 };
		S.side = "style";
	}
	S.menu = null;
	S.recNote = false;
	if (first) endSlate();
};
const act = (el, event) => {
	const a = el.dataset.act;
	const d = el.dataset;
	switch (a) {
		case "add":
			addItem(d.v);
			break;
		case "rec-pick":
			if (RECORDINGS[Number(d.v)][3]) S.recNote = true;
			else addItem("clip");
			break;
		case "look": {
			const look = LOOKS[Number(d.v)];
			const next = { ...look.v };
			if (!S.shown.has("captions")) delete next.capPreset;
			Object.assign(S.v, next);
			S.hoverLook = null;
			break;
		}
		case "cap-select":
			S.sel = { track: "captions", i: capAt() };
			S.side = "style";
			S.menu = null;
			break;
		case "cap-style":
			S.sel = null;
			S.side = "style";
			S.tab = "captions";
			S.scrollTo = "Style样式";
			break;
		case "cap-offer":
			if (d.v === "add") S.shown.add("captions");
			S.tx.offer = false;
			break;
		case "tab":
			S.tab = d.v;
			S.sel = null;
			S.view = "edit";
			break;
		case "select": {
			if (S.split) return;
			if (d.track === "video") {
				S.sel = { track: "video", i: Number(d.i) };
				S.menu = "clip";
				S.menuClip = Number(d.i);
				break;
			}
			S.sel = { track: d.track, i: Number(d.i) };
			if (d.k !== undefined) S.sel.k = Number(d.k);
			S.menu = null;
			S.side = "style";
			if (d.track === "shape")
				S.v.shK = TRACKS.find((t) => t.id === "shape").segs[S.sel.i].kind;
			event.stopPropagation();
			break;
		}
		case "side":
			S.side = d.v;
			S.sel = null;
			S.menu = null;
			break;
		case "speed-set":
			S.speed = Number(d.v);
			S.menu = null;
			break;
		case "shape-tool":
			S.shapeTool = S.shapeTool === Number(d.v) ? null : Number(d.v);
			S.shown.add("shape");
			S.menu = null;
			break;
		case "voice-eq":
			S.side = "style";
			S.tab = "audio";
			S.menu = null;
			break;
		case "tr": {
			const i = Number(d.i);
			S.trs[i] ??= { kind: 0 };
			S.trAt = i;
			S.menu = "transition";
			break;
		}
		case "tr-kind":
			S.trs[S.trAt].kind = Number(d.v);
			break;
		case "tr-remove":
			S.trs[S.trAt] = null;
			S.menu = null;
			break;
		case "sp": {
			const i = Number(d.v);
			const preset = S.sp.list[d.do === "delete" ? S.sp.sub : i];
			if (d.do === "sub") S.sp.sub = S.sp.sub === i ? null : i;
			if (d.do === "apply") {
				S.sp.on = preset;
				S.menu = null;
			}
			if (d.do === "default") S.sp.def = S.sp.def === preset ? null : preset;
			if (d.do === "fresh") S.sp.fresh = !S.sp.fresh;
			if (d.do === "move") {
				const to = i + Number(d.by);
				[S.sp.list[i], S.sp.list[to]] = [S.sp.list[to], S.sp.list[i]];
				S.sp.sub = to;
			}
			if (d.do === "delete") {
				S.sp.list = S.sp.list.filter((p) => p !== preset);
				if (S.sp.on === preset) S.sp.on = null;
				if (S.sp.def === preset) S.sp.def = null;
				S.sp.sub = null;
				S.dialog = null;
				S.menu = "sp";
			}
			break;
		}
		case "step": {
			const cur = S.v[d.k] ?? Number(d.d);
			S.v[d.k] = Math.min(
				Number(d.max),
				Math.max(Number(d.min), Math.round((cur + Number(d.by)) * 10) / 10),
			);
			break;
		}
		case "keys-gen":
			S.keysGen = true;
			setTimeout(() => {
				S.keysEmpty = false;
				S.keysGen = false;
				render();
			}, 1200);
			break;
		case "keys-add": {
			const track = TRACKS.find((t) => t.id === "keyboard");
			const next = track.segs.find((seg) => seg.e > S.t);
			const room = (next ? next.s : TOTAL) - S.t;
			if ((next && next.s <= S.t) || room < 1) break;
			track.segs.push({ s: S.t, e: S.t + Math.min(2, room), l: ["", ""] });
			track.segs.sort((a, b) => a.s - b.s);
			S.keysEmpty = false;
			S.shown.add("keyboard");
			S.sel = {
				track: "keyboard",
				i: track.segs.findIndex((seg) => seg.s === S.t),
			};
			break;
		}
		case "tx-add": {
			const segs = laneList(TRACKS.find((t) => t.id === "captions"));
			const next = segs.find((seg) => seg.e > S.t);
			const room = (next ? next.s : TOTAL) - S.t;
			if ((next && next.s <= S.t) || room < 1) {
				S.tx.note = ["No room for another caption here", "这里放不下新的字幕"];
				break;
			}
			S.tx.note = null;
			segs.push({ s: S.t, e: S.t + Math.min(3, room), l: ["", ""] });
			segs.sort((a, b) => a.s - b.s);
			S.shown.add("captions");
			S.sel = {
				track: "captions",
				i: segs.findIndex((seg) => seg.s === S.t),
			};
			break;
		}
		case "cap-save":
			S.menu = null;
			S.tx.note = [`Saved Product demo.${d.v}`, `已保存 Product demo.${d.v}`];
			break;
		case "word": {
			const i = Number(d.i);
			S.tx.note = null;
			S.tx.sel = event.shiftKey && S.tx.sel ? [S.tx.sel[0], i] : [i, i];
			S.t = tx()[i].at;
			S.playing = false;
			break;
		}
		case "tx-cut":
			cutSelection();
			break;
		case "tx-search":
			S.tx.search = !S.tx.search;
			S.tx.hit = 0;
			break;
		case "tx-step": {
			const count = Math.max(1, txMatches().length);
			S.tx.hit = (S.tx.hit + Number(d.v) + count) % count;
			break;
		}
		case "tx-cut-matches":
			for (const i of txMatches()) tx()[i].cut = true;
			break;
		case "tx-clean":
			S.tx.clean = S.tx.clean ? null : "fillers";
			break;
		case "tx-tab":
			S.tx.clean = d.v;
			break;
		case "tx-cat":
			S.tx.cats[Number(d.v)] = !S.tx.cats[Number(d.v)];
			break;
		case "tx-keep": {
			const i = Number(d.i);
			if (S.tx.keep.has(i)) S.tx.keep.delete(i);
			else S.tx.keep.add(i);
			break;
		}
		case "tx-remove":
			for (const { w, i } of txFillers()) if (!S.tx.keep.has(i)) w.cut = true;
			break;
		case "tx-shorten":
			S.tx.shortened = true;
			break;
		case "tx-listen":
			S.t = Math.max(0, Number(d.v) - 1.5);
			break;
		case "delete-sel":
			vtDeleteSel();
			S.sel = null;
			break;
		case "deselect":
			S.sel = null;
			break;
		case "vt-track":
			vtAddTrack();
			if (slateOn()) endSlate();
			S.menu = null;
			break;
		case "vt-start":
			S.vt = vtNew(0);
			vtAddTrack();
			S.menu = null;
			endSlate();
			break;
		case "vt-remove":
			vtRemove(Number(d.k));
			S.menu = null;
			break;
		case "vt-clip":
			if (d.v !== "mp4" && RECORDINGS[Number(d.v)][3]) {
				S.recNote = true;
				break;
			}
			addVtClip(
				S.menuK ?? 0,
				d.v === "mp4"
					? ["Clip.mp4", "Clip.mp4"]
					: [RECORDINGS[Number(d.v)][0], RECORDINGS[Number(d.v)][1]],
			);
			S.menu = null;
			S.recNote = false;
			break;
		case "vt-kind":
			vtSelLay().kind = Number(d.v);
			break;
		case "vt-with": {
			const lay = vtSelLay();
			lay.with = (Number(vtWith(lay)) + 1) % S.vt.tracks.length;
			break;
		}
		case "vt-reset":
			for (const p of ["F", "Z", "Px", "Py"]) delete S.v[`vt${p}${d.v}`];
			break;
		case "lay-add": {
			const rect = el.getBoundingClientRect();
			const at = ((event.clientX - rect.left) / rect.width) * TOTAL;
			const next = S.vt.layouts.find((x) => x.s > at);
			const end = Math.min(next ? next.s : TOTAL, at + 20);
			if (end - at < 4) break;
			S.vt.layouts.push({
				s: Math.round(at),
				e: Math.round(end),
				kind: 0,
				with: 0,
			});
			S.vt.layouts.sort((x, y) => x.s - y.s);
			S.sel = {
				track: "vtlay",
				i: S.vt.layouts.findIndex((x) => x.s === Math.round(at)),
			};
			S.menu = null;
			S.side = "style";
			break;
		}
		case "lane":
			S.sel = null;
			S.menu = null;
			break;
		case "tg": {
			const cur = S.v[d.k] ?? d.d === "1";
			S.v[d.k] = !cur;
			break;
		}
		case "cycle": {
			const cur = S.v[d.k] ?? Number(d.d);
			S.v[d.k] = (cur + 1) % Number(d.n);
			break;
		}
		case "set":
			S.v[d.k] = Number(d.v);
			if (d.k === "eqPreset")
				for (const key of Object.keys(S.v))
					if (/^eq[FGQ]\d\d$/.test(key)) delete S.v[key];
			break;
		case "swatch":
			S.v.c1 = d.a;
			S.v.c2 = d.b;
			S.v.sw = Number(d.i);
			break;
		case "fold": {
			const cur = S.shut[d.g] ?? d.d === "1";
			S.shut[d.g] = !cur;
			break;
		}
		case "menu":
			S.recNote = false;
			S.menuAt = d.where ?? null;
			S.menu = S.menu === d.m ? null : d.m;
			if (d.k !== undefined && d.k !== "") S.menuK = Number(d.k);
			if (["vtadd", "vtrack"].includes(d.m)) vtAnchor(el);
			if (d.kind) S.sp.kind = d.kind;
			S.sp.sub = null;
			break;
		case "aspect":
			S.aspect = Number(d.v);
			S.menu = null;
			break;
		case "quality":
			S.quality = Number(d.v);
			break;
		case "close":
			S.menu = null;
			S.dialog = null;
			break;
		case "dialog":
			S.dialog = d.d;
			S.menu = null;
			break;
		case "toggle-track":
			if (S.shown.has(d.v)) S.shown.delete(d.v);
			else S.shown.add(d.v);
			if (slateOn()) endSlate();
			break;
		case "speed":
			clips()[S.menuClip].speed = d.v;
			break;
		case "seek":
			S.t = Number(d.v);
			S.playing = false;
			break;
		case "play":
			S.playing = !S.playing;
			if (S.playing) tick();
			break;
		case "split":
			S.split = !S.split;
			break;
		case "tlzoom":
			S.zoom = Math.min(6, Math.max(1, S.zoom + Number(d.v)));
			break;
		case "export":
			S.ex.clip = S.sel?.track === "video" ? S.sel.i : null;
			S.ex.range = 0;
			S.view = "export";
			S.exStage = "form";
			S.menu = null;
			S.sel = null;
			break;
		case "export-clip":
			S.ex.clip = S.menuClip ?? 0;
			S.ex.range = 1;
			S.view = "export";
			S.exStage = "form";
			S.menu = null;
			S.sel = null;
			break;
		case "close-export":
			S.view = "edit";
			S.exStage = "form";
			break;
		case "ex":
			S.ex[d.k] = Number(d.v);
			break;
		case "ext":
			S.ex[d.k] = !S.ex[d.k];
			break;
		case "ao-vis":
			S.v.aoVis = true;
			S.tab = "background";
			break;
		case "enhance":
			S.enhance = !S.enhance;
			S.ex.enhance = S.enhance;
			break;
		case "extrack":
			S.ex.tracks[d.k] = !S.ex.tracks[d.k];
			break;
		case "exst":
			setStage(d.v);
			break;
		default:
			return;
	}
	render();
};
const vtDeleteSel = () => {
	if (S.sel?.track === "vtclip") S.vt.tracks[S.sel.k].clips.splice(S.sel.i, 1);
	if (S.sel?.track === "vtlay") S.vt.layouts.splice(S.sel.i, 1);
	if (S.sel?.track === "vtrack") vtRemove(S.sel.i);
};
const cutSelection = () => {
	const range = txRange();
	if (!range) return;
	const picked = tx().slice(range[0], range[1] + 1);
	const restore = picked.every((w) => w.cut);
	for (const w of picked) w.cut = !restore;
};
const stepSpeed = (by) => {
	S.speed = Math.min(SPEEDS.length - 1, Math.max(0, S.speed + by));
};
let exTimer = null;
const setStage = (stage) => {
	clearInterval(exTimer);
	S.exStage = stage;
	if (stage === "progress") {
		S.exPct = S.exPct && S.exPct < 100 ? S.exPct : 8;
		exTimer = setInterval(() => {
			S.exPct += 6;
			const bar = document.getElementById("ex-bar");
			if (bar) bar.style.width = `${S.exPct}%`;
			if (S.exPct >= 100) {
				clearInterval(exTimer);
				S.exPct = 0;
				S.exStage = "done";
				render();
			}
		}, 260);
	}
};
let last = 0;
const tick = (now) => {
	if (!S.playing) return;
	if (now && last) {
		S.t += (now - last) / 1000;
		if (S.t >= TOTAL) {
			S.t = 0;
		}
		placePlayhead();
	}
	last = now ?? 0;
	requestAnimationFrame(tick);
};
const setKind = (v) => {
	const wasBlank = S.blank;
	S.audioOnly = v === "audio";
	S.blank = v === "blank";
	S.sel = null;
	S.menu = null;
	S.ex.format = S.audioOnly ? 3 : 0;
	if (S.audioOnly && !AO_TABS.includes(S.tab)) S.tab = "audio";
	if (S.blank) {
		S.savedShown ??= S.shown;
		S.shown = new Set(["video"]);
		S.slate = true;
		S.slateState = "idle";
		S.bc = [];
		S.side = "style";
		S.view = "edit";
	} else if (wasBlank) {
		S.shown = S.savedShown ?? S.shown;
		S.savedShown = null;
		S.slate = false;
	}
};
const vtEmpty = () => {
	S.vt = vtNew();
	vtAddTrack();
};
const VT_SCENES = [
	[
		"tracks",
		"Add track popover",
		"添加轨道弹窗",
		() => {
			S.vt = vtSample(1);
			S.menu = "tracks";
		},
	],
	["empty", "Empty row", "空视频轨", vtEmpty],
	[
		"add",
		"Add clip menu",
		"添加片段菜单",
		() => {
			vtEmpty();
			S.menu = "vtadd";
			S.menuK = 0;
			S.menuAt = "lane";
		},
	],
	[
		"side",
		"Side by side",
		"并排",
		() => {
			S.vt = vtSample(1);
			S.t = 48;
		},
	],
	[
		"top",
		"Top and bottom",
		"上下",
		() => {
			S.vt = vtSample(1);
			S.t = 75;
			S.sel = { track: "vtlay", i: 1 };
			S.vtHov = "0";
		},
	],
	[
		"pip",
		"Picture in picture",
		"画中画",
		() => {
			S.vt = vtSample(1);
			S.t = 135;
			S.sel = { track: "vtlay", i: 3 };
		},
	],
	[
		"wipe",
		"Wipe",
		"擦除",
		() => {
			S.vt = vtSample(1);
			S.t = 105;
			S.sel = { track: "vtlay", i: 2 };
		},
	],
	[
		"ended",
		"Track ended",
		"视频轨已结束",
		() => {
			S.vt = vtSample(1);
			S.t = 205;
		},
	],
	[
		"two",
		"Two video tracks",
		"两条视频轨",
		() => {
			S.vt = vtSample(2);
			S.t = 48;
		},
	],
	[
		"three",
		"Three video tracks",
		"三条视频轨",
		() => {
			S.vt = vtSample(3);
			S.t = 48;
		},
	],
	[
		"move",
		"Move and resize",
		"移动和缩放",
		() => {
			S.vt = vtSample(2);
			S.t = 48;
			S.vtHov = "0";
		},
	],
	[
		"free",
		"Free",
		"自由",
		() => {
			S.vt = vtSample(2);
			S.t = 48;
			S.vt.tracks[0].pos = { l: 55, t: 6, w: 40, h: 40 };
			S.vt.tracks[1].pos = { l: 4, t: 58, w: 34, h: 34 };
			S.sel = { track: "layproj", i: 0 };
		},
	],
	[
		"with",
		"With",
		"搭配",
		() => {
			S.vt = vtSample(2);
			S.t = 75;
			S.sel = { track: "vtlay", i: 1 };
		},
	],
	[
		"grid",
		"Grid",
		"宫格",
		() => {
			S.vt = vtSample(3);
			S.t = 135;
			S.sel = { track: "vtlay", i: 2 };
		},
	],
	[
		"large",
		"1 large 2 small",
		"一大两小",
		() => {
			S.vt = vtSample(2);
			S.t = 160;
			S.sel = { track: "vtlay", i: 3 };
		},
	],
	[
		"project",
		"Project layout",
		"项目布局",
		() => {
			S.vt = vtSample(1);
			S.t = 48;
			S.sel = { track: "layproj", i: 0 };
		},
	],
	[
		"track",
		"Video track inspector",
		"视频轨检查器",
		() => {
			S.vt = vtSample(2);
			S.t = 48;
			S.sel = { track: "vtrack", i: 1 };
		},
	],
	[
		"clip",
		"Video track clip",
		"视频轨片段",
		() => {
			S.vt = vtSample(1);
			S.t = 48;
			S.sel = { track: "vtclip", k: 0, i: 0 };
		},
	],
	[
		"audio",
		"Track audio",
		"轨道音频",
		() => {
			S.vt = vtSample(2);
			S.t = 48;
			S.tab = "audio";
		},
	],
	[
		"header",
		"Row menu",
		"轨道菜单",
		() => {
			S.vt = vtSample(2);
			S.menu = "vtrack";
			S.menuK = 0;
		},
	],
	[
		"blank",
		"Blank project start",
		"空白项目起始页",
		() => {
			S.vt = null;
		},
	],
];
const vtGo = (id) => {
	const wantBlank = id === "blank";
	if (S.audioOnly || S.blank !== wantBlank)
		setKind(wantBlank ? "blank" : "screen");
	S.view = "edit";
	S.sel = null;
	S.menu = null;
	S.menuXY = null;
	S.vtHov = null;
	S.side = "style";
	if (S.tab === "audio") S.tab = "background";
	for (const key of Object.keys(S.v)) if (key.startsWith("vt")) delete S.v[key];
	VT_SCENES.find(([k]) => k === id)[3]();
};
const pact = (el) => {
	const d = el.dataset;
	if (d.pact === "display") S.display = d.v;
	if (d.pact === "exst") setStage(d.v);
	if (d.pact === "clips") S.noClips = d.v === "true";
	if (d.pact === "keys-empty") {
		S.keysEmpty = d.v === "true";
		S.keysGen = false;
		if (S.keysEmpty) S.shown.add("keyboard");
	}
	if (d.pact === "tx-empty") {
		S.tx.empty = d.v === "true";
		S.tx.offer = false;
	}
	if (d.pact === "tx-make") {
		S.tx.empty = false;
		S.tx.offer = !S.shown.has("captions");
	}
	if (d.pact === "slate") {
		if (d.v === "edited") {
			S.slate = false;
			S.slateState = "idle";
			if (!S.bc.length) addCanvas();
		} else {
			S.slate = true;
			S.slateState = d.v;
		}
		S.menu = null;
	}
	if (d.pact === "cap-shown") {
		if (d.v === "true") S.shown.add("captions");
		else S.shown.delete("captions");
	}
	if (d.pact === "kind") setKind(d.v);
	if (d.pact === "vt") {
		if (d.v === "off") S.vt = null;
		else if (d.v === "empty") vtEmpty();
		else S.vt = vtSample(Number(d.v));
		S.sel = null;
		S.menu = null;
	}
	if (d.pact === "vt-go") {
		vtGo(d.v);
		if (["vtadd", "vtrack"].includes(S.menu)) {
			render();
			const anchor = document.querySelector(
				S.menu === "vtrack"
					? `.vt-row .gutter[data-i="${S.menuK}"]`
					: `.vt-row .lane-add[data-k="${S.menuK}"]`,
			);
			if (anchor) vtAnchor(anchor);
		}
		document.getElementById("stage").scrollIntoView({ block: "start" });
	}
	render();
};

document.addEventListener("click", (event) => {
	const p = event.target.closest("[data-pact]");
	if (p) return pact(p);
	const el = event.target.closest("[data-act]");
	if (el) return act(el, event);
	if (S.menu && !event.target.closest(".pop")) {
		S.menu = null;
		render();
	}
});
document.addEventListener("input", (event) => {
	const el = event.target;
	const key = el.dataset?.range;
	if (!key) return;
	const value = Number(el.value);
	if (S.hoverLook !== null) {
		S.hoverLook = null;
		applyPreview();
	}
	if (key === "__zoom") {
		S.zoom = value;
		el.style.setProperty("--p", `${percent(value, 1, 6)}%`);
		document.getElementById("tl-inner").style.width = `${value * 100}%`;
		return;
	}
	S.v[key] = value;
	el.style.setProperty("--p", `${percent(el.value, el.min, el.max)}%`);
	el.nextElementSibling.textContent = `${value}${el.dataset.unit}`;
	if (key.startsWith("eq")) return render();
	applyPreview();
});
document.addEventListener("keydown", (event) => {
	if (event.target.closest?.("input,textarea,[contenteditable]")) return;
	if (event.key === " ") {
		event.preventDefault();
		S.playing = !S.playing;
		if (S.playing) tick();
		render();
	}
	if (event.key === "s") {
		S.split = !S.split;
		render();
	}
	if (event.key === "<" || event.key === ">") {
		stepSpeed(event.key === ">" ? 1 : -1);
		render();
	}
	if (event.key === "Delete" && ["vtclip", "vtlay"].includes(S.sel?.track)) {
		vtDeleteSel();
		S.sel = null;
		render();
	}
	if (event.key === "Delete" && S.side === "transcript" && S.tx.sel) {
		cutSelection();
		render();
	}
	if (event.key === "Escape") {
		if (S.dialog || S.menu) {
			S.dialog = null;
			S.menu = null;
		} else if (S.split) S.split = false;
		else if (S.shapeTool !== null) S.shapeTool = null;
		else if (S.sel) S.sel = null;
		else if (S.tx.sel) S.tx.sel = null;
		else S.side = "style";
		render();
	}
});
document.addEventListener("dblclick", (event) => {
	const word = event.target.closest('[data-act="word"]');
	if (!word) return;
	S.tx.edit = Number(word.dataset.i);
	S.tx.sel = null;
	render();
	const input = document.getElementById("w-edit");
	input?.focus();
	input?.select();
});
document.addEventListener("keydown", (event) => {
	if (event.target.id !== "w-edit") return;
	const list = tx();
	const at = S.tx.edit;
	if (event.key === "Escape") S.tx.edit = null;
	else if (event.key === "Enter" || event.key === "Tab") {
		event.preventDefault();
		const text = event.target.value.trim();
		if (text) list[at].text = text;
		S.tx.edit = event.key === "Tab" && at + 1 < list.length ? at + 1 : null;
	} else return;
	render();
	const input = document.getElementById("w-edit");
	input?.focus();
	input?.select();
});
document.addEventListener("mouseover", (event) => {
	const card = event.target.closest?.(".look");
	const next = card ? Number(card.dataset.look) : null;
	if (next === S.hoverLook) return;
	S.hoverLook = next;
	applyPreview();
});
let drag = null;
document.addEventListener("pointerdown", (event) => {
	const cap = event.target.closest?.(".cap-line[data-act]");
	if (!cap) return;
	const rect = cap.getBoundingClientRect();
	drag = {
		cap,
		frame: cap.closest(".canvas").getBoundingClientRect(),
		handle: event.target.closest(".h")?.dataset.h ?? null,
		x: event.clientX,
		y: event.clientY,
		cx: rect.left + rect.width / 2,
		cy: rect.top + rect.height / 2,
		size: S.v.capSize ?? 24,
		moved: false,
	};
	cap.setPointerCapture(event.pointerId);
});
document.addEventListener("pointermove", (event) => {
	if (!drag) return;
	const dx = event.clientX - drag.x;
	const dy = event.clientY - drag.y;
	if (!drag.moved && Math.hypot(dx, dy) < 3) return;
	drag.moved = true;
	if (drag.handle) {
		const was = Math.hypot(drag.x - drag.cx, drag.y - drag.cy) || 1;
		const now = Math.hypot(event.clientX - drag.cx, event.clientY - drag.cy);
		S.v.capSize = Math.min(
			100,
			Math.max(12, Math.round(drag.size * (now / was))),
		);
	} else {
		const { frame } = drag;
		S.v.capPos = 0;
		S.v.capX = Math.min(
			100,
			Math.max(
				0,
				Math.round(((drag.cx + dx - frame.left) / frame.width) * 1000) / 10,
			),
		);
		S.v.capY = Math.min(
			100,
			Math.max(
				0,
				Math.round(((drag.cy + dy - frame.top) / frame.height) * 1000) / 10,
			),
		);
	}
	drag.cap.setAttribute("style", capPlace());
});
document.addEventListener("pointerup", () => {
	drag = null;
});
document.addEventListener("dragover", (event) => {
	const target = event.target.closest?.("#slate");
	if (!target) return;
	event.preventDefault();
	target.classList.add("over");
});
document.addEventListener("dragleave", (event) => {
	const target = event.target.closest?.("#slate");
	if (target && !target.contains(event.relatedTarget))
		target.classList.remove("over");
});
document.addEventListener("drop", (event) => {
	if (!event.target.closest?.("#slate")) return;
	event.preventDefault();
	const kinds = [...event.dataTransfer.files].map(
		(file) => file.type.split("/")[0],
	);
	const kind = ["video", "image", "audio"].find((k) => kinds.includes(k));
	if (!kind) {
		S.slateState = "unsupported";
		return render();
	}
	addItem(kind === "video" ? "clip" : kind === "audio" ? "audio" : "image");
	render();
});
let divDrag = null;
document.addEventListener("pointerdown", (event) => {
	const knob = event.target.closest?.("#vt .vt-div b");
	if (!knob) return;
	const root = knob.closest(".vt");
	root.classList.add("dragging");
	divDrag = { root, vertical: knob.parentElement.classList.contains("h") };
	knob.setPointerCapture(event.pointerId);
});
const syncRange = (key, unit) => {
	const range = document.getElementById(`r-${key}`);
	if (!range) return;
	range.value = S.v[key];
	range.style.setProperty(
		"--p",
		`${percent(range.value, range.min, range.max)}%`,
	);
	range.nextElementSibling.textContent = `${S.v[key]}${unit}`;
};
document.addEventListener("pointermove", (event) => {
	if (!divDrag) return;
	const rect = divDrag.root.getBoundingClientRect();
	const share = divDrag.vertical
		? (event.clientY - rect.top) / rect.height
		: (event.clientX - rect.left) / rect.width;
	S.v.vtDiv = Math.min(90, Math.max(10, Math.round(share * 100)));
	vtApply();
	syncRange("vtDiv", "%");
});
document.addEventListener("pointerup", () => {
	divDrag?.root.classList.remove("dragging");
	divDrag = null;
});
const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
let vtDrag = null;
document.addEventListener("pointerdown", (event) => {
	const pane = event.target.closest?.("#vt .cp");
	if (!pane || event.button !== 0 || event.target.closest(".cp-add")) return;
	const handle = event.target.closest(".cp-h")?.dataset.h ?? null;
	const grip = Boolean(event.target.closest("[data-grip]"));
	const mode = handle ? "size" : grip ? "move" : "pan";
	if (mode === "pan" && pane.classList.contains("empty")) return;
	const id = pane.dataset.id;
	vtDrag = {
		root: pane.closest(".vt"),
		pane,
		id,
		mode,
		handle,
		x: event.clientX,
		y: event.clientY,
		px: S.v[`vtPx${id}`] ?? 0,
		py: S.v[`vtPy${id}`] ?? 0,
		start: null,
		moved: false,
	};
	pane.setPointerCapture(event.pointerId);
	event.preventDefault();
});
document.addEventListener("pointermove", (event) => {
	if (!vtDrag) return;
	const dx = event.clientX - vtDrag.x;
	const dy = event.clientY - vtDrag.y;
	if (!vtDrag.moved && Math.hypot(dx, dy) < 3) return;
	const { id, mode, handle } = vtDrag;
	if (!vtDrag.moved) {
		vtDrag.moved = true;
		vtDrag.root.classList.add("dragging");
		S.vtHov = id;
		if (mode !== "pan") {
			vtFree();
			vtDrag.start = { ...vtOwn(id) };
		}
	}
	if (mode === "pan") {
		const r = vtDrag.pane.getBoundingClientRect();
		S.v[`vtPx${id}`] = Math.round(
			clamp(vtDrag.px + (dx / r.width) * 100, -50, 50),
		);
		S.v[`vtPy${id}`] = Math.round(
			clamp(vtDrag.py + (dy / r.height) * 100, -50, 50),
		);
		return vtApply();
	}
	const rect = vtDrag.root.getBoundingClientRect();
	const fx = (dx / rect.width) * 100;
	const fy = (dy / rect.height) * 100;
	const s = vtDrag.start;
	const own = vtOwn(id);
	if (mode === "move") {
		own.l = clamp(s.l + fx, 0, 100 - s.w);
		own.t = clamp(s.t + fy, 0, 100 - s.h);
		return vtApply();
	}
	const left = handle.includes("l");
	const top = handle.includes("t");
	const ratio = s.h / s.w;
	const grow = ((left ? -fx : fx) + (top ? -fy : fy) / ratio) / 2;
	const maxW = left ? s.l + s.w : 100 - s.l;
	const maxH = top ? s.t + s.h : 100 - s.t;
	const w = clamp(s.w + grow, 10, Math.min(maxW, maxH / ratio));
	const h = w * ratio;
	own.w = w;
	own.h = h;
	own.l = left ? s.l + s.w - w : s.l;
	own.t = top ? s.t + s.h - h : s.t;
	vtApply();
});
document.addEventListener("pointerup", () => {
	if (!vtDrag) return;
	const { moved, root } = vtDrag;
	root.classList.remove("dragging");
	vtDrag = null;
	S.vtHov = null;
	if (moved) render();
});
document.addEventListener(
	"wheel",
	(event) => {
		const pane = event.target.closest?.("#vt .cp");
		if (!pane || pane.classList.contains("empty")) return;
		event.preventDefault();
		const key = `vtZ${pane.dataset.id}`;
		S.v[key] = clamp(
			(S.v[key] ?? 100) + (event.deltaY < 0 ? 10 : -10),
			100,
			300,
		);
		vtApply();
		syncRange(key, "%");
	},
	{ passive: false },
);
window.addEventListener("resize", fit);

const table = (id, cls, rows) => {
	document.getElementById(id).innerHTML =
		`<table class="${cls}"><tbody>${rows.map((r) => `<tr>${r.map((c, i) => `<td class="${i ? "" : "dim"}">${Array.isArray(c) ? L(c[0], c[1]) : c}</td>`).join("")}</tr>`).join("")}</tbody></table>`;
};
const VT_DEFAULTS = { d: 50, size: 30, corner: 1 };
const VT_GAL = [
	[
		0,
		1,
		["Side by side", "并排"],
		[
			"Main and one video track. Drag the divider to give one side more room.",
			"主轨和一条视频轨。拖动分隔线，让一侧占得更多。",
		],
		{},
	],
	[
		1,
		1,
		["Top and bottom", "上下"],
		[
			"For wide videos that would lose their edges side by side.",
			"宽屏视频并排会被裁掉两边，上下排开更合适。",
		],
		{},
	],
	[
		2,
		1,
		["Picture in picture", "画中画"],
		[
			"The video track sits in a corner over Main. The slider sets its size.",
			"视频轨放在主轨上方的一角，滑块调整大小。",
		],
		{},
	],
	[
		3,
		1,
		["Wipe", "擦除"],
		[
			"One frame split at the divider: Main on the left, the video track on the right.",
			"同一画面以分隔线为界：左边主轨，右边视频轨。",
		],
		{},
	],
	[
		4,
		1,
		["Main only", "仅主轨"],
		[
			"Main alone, full frame. Use it before the video tracks start.",
			"只显示主轨，占满画面，适合视频轨开始之前。",
		],
		{},
	],
	[
		5,
		1,
		["Video only", "仅视频轨"],
		["The video track alone, full frame.", "只显示视频轨，占满画面。"],
		{},
	],
	[
		6,
		3,
		["Grid", "宫格"],
		[
			"Every picture in a grid: 2×2 for four. More pictures add columns first.",
			"所有画面排成宫格：四个是 2×2。画面更多时先加列。",
		],
		{},
	],
	[
		7,
		2,
		["1 large 2 small", "一大两小"],
		[
			"Main on the left two thirds, the others stacked in the right third.",
			"主轨占左边三分之二，其余叠在右边三分之一。",
		],
		{},
	],
	[
		FREE,
		3,
		["New tracks", "新加的轨"],
		[
			"Each new track starts at 30% in the bottom-right corner; the next one sits to its left, then a row up.",
			"新轨从右下角开始，大小 30%；下一条在它左边，排满一行再往上。",
		],
		{},
	],
	[
		0,
		1,
		["Track not playing", "视频轨未播放"],
		[
			"Before it starts or after it ends the pane shows the background, not a frozen frame.",
			"开始之前或结束之后，这一格显示背景，不会停在某一帧。",
		],
		{ empty: "0" },
	],
	[
		0,
		1,
		["Fit", "适应"],
		[
			"Nothing is cropped and the rest is borders. Fill crops from the centre instead.",
			"不裁剪，其余部分留边。“填充”则从中心裁剪。",
		],
		{ fit: "0" },
	],
];
const renderVtDocs = () => {
	const heads = {
		"t-vt": ["Video tracks", "视频轨"],
		"l-vt": [
			"More videos that play at the same time as the main one, each in its own place in the frame. Press a state to load it into the editor above.",
			"和主视频同时播放的更多视频，每个在画面里有自己的位置。按一个状态，上面的编辑器就会切到它。",
		],
		"vt-layouts": ["Layouts", "布局"],
		"vt-timeline": ["Timeline", "时间轴"],
		"vt-inspector": ["Inspector", "检查器"],
		"vt-preview": ["On the preview", "在预览上"],
		"vt-audio": ["Audio", "音频"],
		"vt-rules": ["Rules", "规则"],
		"vt-start": ["Blank project start", "空白项目起点"],
		"vt-compare": ["References", "参考"],
	};
	for (const [id, text] of Object.entries(heads))
		document.getElementById(id).innerHTML = L(text[0], text[1]);
	document.getElementById("vt-go").innerHTML = VT_SCENES.map(
		([v, en, zh]) =>
			`<button class="btn" data-pact="vt-go" data-v="${v}">${L(en, zh)}</button>`,
	).join("");
	const gal = document.getElementById("vt-gal");
	const galV = VT_GAL.map(([kind, n]) => {
		const v = vtNew(kind);
		for (let k = 0; k < n; k++) v.tracks.push(vtTrack(k));
		return v;
	});
	gal.innerHTML = VT_GAL.map(
		([, , name, text], i) =>
			`<figure class="gcard"><div class="canvas vt-mini">${vtLayer(galV[i])}</div><figcaption><b>${L(name[0], name[1])}</b><p>${L(text[0], text[1])}</p></figcaption></figure>`,
	).join("");
	gal.querySelectorAll(".vt-mini").forEach((node, i) => {
		const opt = VT_GAL[i][4];
		const v = galV[i];
		vtPlace(node.firstElementChild, v, v.proj, VT_DEFAULTS, {
			empty: { [opt.empty]: true },
			frame: opt.fit ? { [opt.fit]: { ...VT_FRAME, fit: true } } : {},
			hov: null,
		});
	});
	table("vt-timeline-t", "doc", [
		[
			["Add track › Video track", "添加轨道 › 视频轨"],
			[
				"Adds one more video track on every click; it never shows as added and there is no limit. Not offered for audio-only projects.",
				"每点一次就多加一条视频轨，不会显示为已添加，也没有数量上限。仅音频项目不提供。",
			],
		],
		[
			["Video track rows", "视频轨行"],
			[
				"44 high each, in order under the Clip row: Video 1 directly under it, then Video 2, Video 3. Empty, a row shows Add clip, which opens From a recording (the library's recordings) and From an MP4 file. Clips are bars like the video clips, with a muted speaker glyph while muted. Drag a bar to move it, drag its edges to trim, Delete removes it.",
				"每行 44 高，按顺序排在片段轨下面：视频 1 紧贴着它，然后是视频 2、视频 3。空的时候显示“添加片段”，打开“来自录制”（资源库里的录制）和“来自 MP4 文件”。片段是和视频片段一样的条，静音时带一个静音喇叭图标。拖动条来移动，拖两端来修剪，Delete 删除。",
			],
		],
		[
			["Stacking order", "层级"],
			[
				"A row higher up draws its picture on a higher layer: Video 1 covers Video 2 where they overlap. Main is the base picture under every video track.",
				"轨道越靠上，画面越在上层：视频 1 和视频 2 重叠时，视频 1 在上面。主轨是所有视频轨下面的底图。",
			],
		],
		[
			["Row header", "轨道名"],
			[
				"Icon and name, Video 1 or 视频 1. Pressing it selects the track and opens its inspector. The chevron that shows on hover opens the row menu: Add clip, Remove video track.",
				"图标和名称（视频 1）。按它选中这条轨道，打开它的检查器。悬停时出现的箭头打开这一行的菜单：添加片段、移除视频轨。",
			],
		],
		[
			["Layout lane", "布局轨"],
			[
				"One row, 26 high, under the last video track, in the scene colour. Click empty space to add a segment, drag it to move, drag its edges to resize. The slanted ends are the transition in and out; drag one to change its length. A segment moved into Free by hand says Free.",
				"只有一行，26 高，在最后一条视频轨下面，用场景的颜色。点击空白处添加一段，拖动来移动，拖两端调整长度。两端的斜角是入场和出场过渡，拖它改变时长。在画布上手动摆过的段显示“自由”。",
			],
		],
		[
			["Project layout", "项目布局"],
			[
				"Where no segment covers a time, the project layout applies. Press the Layout header to edit it; an empty lane names it, for example Project layout: Free.",
				"没有布局段覆盖的时间，用项目布局。按“布局”轨道名来编辑它；布局轨为空时会写出它，比如“项目布局：自由”。",
			],
		],
		[
			["Changing layout", "切换布局"],
			[
				"Between two segments the pictures slide and fade over the transition length, instantly with reduced motion. Play the preview across 1:00 to 2:30 to see it.",
				"两段之间，画面在过渡时长内滑动和淡入淡出，减少动态效果时直接切换。把预览从 1:00 播到 2:30 就能看到。",
			],
		],
		[
			["Undo and redo", "撤销和重做"],
			[
				"Adding or removing a track, adding, moving, trimming and removing clips and layout segments, moving or resizing a picture, and every inspector change are each one step.",
				"添加或移除视频轨，添加、移动、修剪、移除片段和布局段，在画布上移动或缩放画面，以及检查器里的每次改动，各算一步。",
			],
		],
	]);
	table("vt-inspector-t", "doc", [
		[
			["Layout tiles", "布局图块"],
			[
				"Six tiles, each with a small picture: Side by side, Top and bottom, Picture in picture, Wipe, Main only, Video only. With Main and two or more video tracks, Grid and 1 large 2 small follow. A sentence for each is in its tooltip.",
				"六个图块，每个带一张小图：并排、上下、画中画、擦除、仅主轨、仅视频轨。有主轨加两条及以上视频轨时，后面多出宫格和一大两小。每一个的一句说明在提示里。",
			],
		],
		[
			["One-shot placement", "一次性摆放"],
			[
				"A tile places the pictures; it does not lock them. Moving or resizing any picture on the preview turns the layout at that time into Free.",
				"图块只是把画面摆好，不会锁住。在预览上移动或缩放任何一个画面，这一时间的布局就变成“自由”。",
			],
		],
		[
			["Free", "自由"],
			[
				"No tile is selected and a Free label sits above the tiles; every picture is where it was put. Its tooltip says a tile places them again.",
				"没有选中的图块，图块上方显示“自由”；每个画面都停在摆放的位置。提示里说明选一个图块可以重新摆放。",
			],
		],
		[
			["With", "搭配"],
			[
				"The first six tiles act on Main and one video track. With two or more tracks, a With dropdown under the tiles picks which one, Video 1 by default; the other tracks keep their own place. Grid and 1 large 2 small place every picture and hide it.",
				"前六个图块作用于主轨和一条视频轨。有两条及以上视频轨时，图块下方的“搭配”下拉选择是哪一条，默认视频 1；其他轨道保持自己的位置。宫格和一大两小摆放所有画面，这时不显示它。",
			],
		],
		[
			["Divider", "分隔线"],
			[
				"A 10 to 90% slider for Side by side, Top and bottom and Wipe. Hidden for the others. For Picture in picture it becomes Inset size, 15 to 50%, and a four-corner picker sets the corner.",
				"并排、上下和擦除用 10 到 90% 的滑块。其他布局时隐藏。画中画时它变成“画中画大小”（15 到 50%），再多一个四角选择器来选角落。",
			],
		],
		[
			["Transition in and out", "入场和出场过渡"],
			[
				"0 to 2 s each, 0.3 s by default, the same two rows as the Scene inspector, for segments only. The edge ramps on the layout lane follow them.",
				"各 0 到 2 秒，默认 0.3 秒，和场景检查器里的两行一样，只有布局段有。布局轨两端的斜角跟随它们。",
			],
		],
		[
			["Project layout", "项目布局"],
			[
				"The same tiles, With, divider and framing as a segment, without transitions and without Delete. A new project's is Free with every picture at its default place.",
				"和布局段一样的图块、搭配、分隔线和取景，没有过渡，也不能删除。新项目的项目布局是“自由”，每个画面在默认位置。",
			],
		],
		[
			["Framing", "取景"],
			[
				"One group per picture: Main framing, Video 1 framing. A layout shows Main and its With track; Free, Grid and 1 large 2 small show every picture. Fill crops from the centre and is the default; Fit keeps the whole picture with borders. Zoom is 100 to 300%. Reset framing clears fill or fit, zoom and pan.",
				"每个画面一组：主轨取景、视频 1 取景。布局里显示主轨和它搭配的那条；自由、宫格和一大两小显示所有画面。“填充”从中心裁剪，是默认值；“适应”保留整幅画面，其余留边。缩放 100 到 300%。“重置取景”清除填充或适应、缩放和平移。",
			],
		],
		[
			["Video track", "视频轨"],
			[
				"Selecting the row header: that track's framing, then Track audio with Mute (on by default) and Volume, 0 to 200%.",
				"选中轨道名：这条轨道的取景，然后是轨道音频，有静音（默认开）和音量（0 到 200%）。",
			],
		],
		[
			["Video track clip", "视频轨片段"],
			[
				"Source, start, end and duration; Clip audio with its own Mute (on by default) and Volume; then the track's framing and Track audio.",
				"来源、开始、结束、时长；片段音频，有自己的静音（默认开）和音量；然后是这条轨道的取景和轨道音频。",
			],
		],
	]);
	table("vt-preview-t", "doc", [
		[
			["Hover outline and chip", "悬停描边和标签"],
			[
				"Pointing at a picture outlines it and shows a chip with its name, Main or Video 1, so it is clear what a drag will act on. In Wipe the video track's chip sits on the right.",
				"指到一个画面上，它会描边并显示带名称的标签（主轨或视频 1），一看就知道拖动会作用在哪个画面上。擦除布局下，视频轨的标签在右边。",
			],
		],
		[
			["Move", "移动"],
			[
				"The chip is the grip: drag it to move the picture, kept inside the frame. Try it on Video 1 in the editor above.",
				"标签就是抓手：拖动它移动画面，画面不会移出画框。可以在上面的编辑器里拖视频 1 试试。",
			],
		],
		[
			["Resize", "缩放画面"],
			[
				"Four square handles on the outline's corners. Dragging one resizes the picture from the opposite corner and keeps its shape, from 10% to the edge of the frame.",
				"描边四角各有一个方形手柄。拖动一个，画面以对角为基准缩放并保持比例，最小 10%，最大到画框边缘。",
			],
		],
		[
			["Drag inside a picture", "在画面里拖动"],
			[
				"Pans that picture inside its place; the cursor is a hand. Reset framing in the inspector undoes it.",
				"在它的位置里平移画面，光标是手形。检查器里的“重置取景”可以还原。",
			],
		],
		[
			["Scroll over a picture", "在画面上滚轮"],
			[
				"Zooms its framing, 100 to 300%; the Zoom slider follows.",
				"缩放它的取景，100 到 300%，缩放滑块跟着动。",
			],
		],
		[
			["Divider handle", "分隔线手柄"],
			[
				"A white 24 px round handle on the divider line, for Side by side, Top and bottom and Wipe. Drag it to move the divider, 10 to 90%; the Divider slider follows.",
				"分隔线上的白色 24 px 圆形手柄，用于并排、上下和擦除。拖动它移动分隔线（10 到 90%），分隔线滑块跟着动。",
			],
		],
		[
			["New track position", "新轨的位置"],
			[
				"Picture in picture in the bottom-right corner, 30% of the frame with a 3% margin. A second new track sits to the left of the first, a third to the left of that, then the next row up, so they never stack on each other.",
				"右下角画中画，画框的 30%，边距 3%。第二条新轨在第一条左边，第三条再往左，排满一行再往上，不会叠在一起。",
			],
		],
	]);
	table("vt-audio-t", "doc", [
		[
			["Default", "默认"],
			[
				"Only Main plays. Every video track starts muted, so soundtracks never clash.",
				"默认只播放主轨。每条视频轨开始时是静音的，几路声音不会打架。",
			],
		],
		[
			["Audio tab", "音频页"],
			[
				"With video tracks, groups come first: Clip track, then one per video track, each with Mute and Volume (0 to 200%).",
				"有视频轨时，前面先列几组：片段轨，然后每条视频轨一组，各有静音和音量（0 到 200%）。",
			],
		],
		[
			["Video track clip", "视频轨片段"],
			[
				"Its inspector has its own Mute and Volume. The clip's speaker glyph on the row shows while the clip or its track is muted.",
				"它的检查器里有自己的静音和音量。片段或它所在的轨道静音时，行上的片段带喇叭图标。",
			],
		],
		[
			["Export", "导出"],
			[
				"The export mixes the same way as the preview.",
				"导出按和预览一样的方式混音。",
			],
		],
	]);
	table("vt-rules-t", "doc", [
		[
			["Any number of tracks", "轨道数量不限"],
			[
				"Add track › Video track adds another each time; Remove video track is in each row menu. Removing the last one leaves the project with Main alone.",
				"添加轨道 › 视频轨每次多加一条；“移除视频轨”在每一行的菜单里。移除最后一条后，项目只剩主轨。",
			],
		],
		[
			["Track not playing", "视频轨未播放"],
			[
				"Where no clip of a track plays, its pane shows the project background, not a frozen frame. Main alone at full frame is what Main only is for. Jump to 3:25 in the editor above.",
				"一条轨道上没有片段在播放时，它那一格显示项目背景，不会停在某一帧。想让主轨单独占满，用“仅主轨”。在上面的编辑器里跳到 3:25 就能看到。",
			],
		],
		[
			["Camera split-screen scene", "摄像头分屏场景"],
			[
				"Under an active layout the video tracks own the frame and the camera is drawn as in the default scene. The Scene inspector says so; Hide camera still hides it.",
				"布局生效时，视频轨占据画面，摄像头按默认场景绘制。场景检查器里有一行说明；仍可用“隐藏摄像头”把它藏起来。",
			],
		],
		[
			["Zoom segments", "缩放片段"],
			["They act on Main's picture only.", "它们只作用于主轨的画面。"],
		],
		[
			["Cursor", "光标"],
			[
				"A clip from a Studio recording draws its own cursor in its pane, with the project's cursor style.",
				"来自工作室录制的片段，在它自己那一格里画自己的光标，样式用项目的光标样式。",
			],
		],
		[
			["Audio-only projects", "仅音频项目"],
			[
				"The Video track entry is not in Add track.",
				"添加轨道里没有“视频轨”这一项。",
			],
		],
		[
			["Projects with a comparison track", "带对比轨的项目"],
			[
				"A project saved with the earlier comparison track opens with it as Video 1 and the project layout set to Side by side, so it looks and exports exactly as before. Its layout segments are kept.",
				"之前保存的带对比轨的项目，打开时对比轨变成视频 1，项目布局设为并排，外观和导出和以前完全一样。原来的布局段保留。",
			],
		],
		[
			["Older projects and export", "旧项目和导出"],
			[
				"A project without video tracks looks and exports as before. With them, the export matches the preview.",
				"没有视频轨的项目，外观和导出和以前一样。有视频轨时，导出和预览一致。",
			],
		],
	]);
	table("vt-start-t", "doc", [
		[
			["Slate row", "起始页一行"],
			[
				"Compare clips, with Two clips side by side under it, is the first row of the slate list. Pick Blank project in the view row, or press the button Blank project start above.",
				"“对比片段”，下面一行小字“两个片段并排”，是起始页列表的第一行。在视图行选“空白项目”，或按上面的“空白项目起始页”。",
			],
		],
		[
			["After pressing it", "按下之后"],
			[
				"Video 1 is created with the project layout set to Side by side, and the slate closes. The preview shows two empty halves, each with Add clip: Main uses the Add clips menu, Video 1 its own menu. Both rows say how to add their first clip.",
				"创建视频 1，项目布局设为并排，起始页关闭。预览里是两个空的格子，各有“添加片段”：主轨用“添加片段”菜单，视频 1 用自己的菜单。两条轨道都提示如何添加第一个片段。",
			],
		],
	]);
	document.getElementById("vt-compare-l").innerHTML = L(
		"Used: corner handles and a move grip on the canvas (OBS, DaVinci Resolve's transform), any number of video tracks stacked by row (Shotcut, Kdenlive, DaVinci Resolve), and presets that place pictures once instead of locking them (OpenShot, Kdenlive's composite presets).",
		"借鉴了：画布上的四角手柄和移动抓手（OBS、DaVinci Resolve 的变换），按行叠放、数量不限的视频轨（Shotcut、Kdenlive、DaVinci Resolve），以及只摆放一次、不锁住画面的预设（OpenShot、Kdenlive 的合成预设）。",
	);
	table("vt-compare-t", "doc", [
		[
			["Editor", "编辑器"],
			["How it does it", "做法"],
			["What we took", "我们借鉴了什么"],
		],
		[
			["Shotcut", "Shotcut"],
			[
				"Any number of video tracks; the upper track is drawn on top. Each clip is sized and placed with the Size, Position & Rotate filter, with handles on the preview.",
				"视频轨数量不限，上面的轨道画在上层。每个片段用“大小、位置和旋转”滤镜调整，预览上有手柄。",
			],
			[
				"Stacking by row and handles on the preview, without a filter per track: each track has its own place directly.",
				"按行决定层级、预览上的手柄，但不用给每条轨道加滤镜：每条轨道直接有自己的位置。",
			],
		],
		[
			["Kdenlive", "Kdenlive"],
			[
				"Many tracks with compositing and a transform per clip, plus composite presets. Its monitor has a before and after split for an effect, in the preview only.",
				"多条轨道加合成，每个片段单独变换，另有合成预设。监视器里有效果前后对比的分屏，只在预览里。",
			],
			[
				"Presets as a starting point, and the wipe divider as part of the export.",
				"预设作为起点，擦除的分隔线是导出的一部分。",
			],
		],
		[
			["OpenShot", "OpenShot"],
			[
				"Each clip is scaled and placed by hand, with preset layouts in the clip menu and scale modes such as crop and best fit.",
				"每个片段手动缩放和摆放，片段菜单里有预设布局，缩放模式有裁剪和最佳适配等。",
			],
			[
				"Preset layouts as tiles that place once, and Fill and Fit as the crop and best-fit modes.",
				"把预设布局做成只摆放一次的图块，用“填充”和“适应”对应裁剪和最佳适配。",
			],
		],
		[
			["DaVinci Resolve", "DaVinci Resolve"],
			[
				"Any number of video tracks, higher ones on top; a transform per clip sets position, size and zoom, with on-screen controls in the viewer.",
				"视频轨数量不限，越高的轨道越在上层；每个片段用变换设置位置、大小和缩放，查看器里有屏幕控件。",
			],
			[
				"Position and size per picture, edited on the preview, and per-picture zoom and pan.",
				"每个画面的位置和大小在预览上编辑，每个画面单独缩放和平移。",
			],
		],
		[
			["OBS Studio", "OBS Studio"],
			[
				"Sources on a canvas: an outline with corner handles resizes, dragging inside moves; the source list order sets which one is on top.",
				"画布上的来源：描边四角的手柄调整大小，在里面拖动来移动；来源列表的顺序决定谁在上层。",
			],
			[
				"The outline and corner handles. Moving uses the name chip instead, since a drag inside a picture already pans its framing.",
				"描边和四角手柄。移动改用名称标签，因为在画面里拖动已经用来平移取景。",
			],
		],
	]);
};
const renderDocs = () => {
	const heads = {
		"t-live": ["Editor", "编辑器"],
		"l-live": [
			"The chosen layout: preview and side panel on top, a full-width timeline below, export on its own page. Press a segment for its settings, a video clip for its menu, a cut between clips for its transition, Export for the export page.",
			"选定的布局：上面是预览和侧边面板，下面是全宽时间轴，导出是整页。按段落看它的设置，按视频片段打开菜单，按片段之间的切点设置转场，按“导出”进入导出页。",
		],
		"t-layout": ["Layout", "布局"],
		"l-layout": [
			"Sizes at the default 1275 × 800 window.",
			"默认 1275 × 800 窗口下的尺寸。",
		],
		"t-timeline": ["Timeline", "时间轴"],
		"l-timeline": [
			"Modelled on 剪映 and OpenCut: tools above the tracks, height by importance, a colour per segment type. The playhead takes foreground: white on dark, near-black on light.",
			"参考剪映和 OpenCut：工具在轨道上方，高度按重要程度分配，每类段落一种颜色。播放头保持白色。",
		],
		"t-states": ["Other states", "其他状态"],
		"l-states": [
			"What the window shows outside normal editing.",
			"正常编辑之外，窗口显示什么。",
		],
		"t-inv": ["Where everything went", "每项功能的位置"],
		"l-inv": [
			"Every current capability keeps a place. Implementation tickets check against this list.",
			"现有功能都有位置，实现工单按这张表核对。",
		],
	};
	for (const [id, text] of Object.entries(heads))
		document.getElementById(id).innerHTML = L(text[0], text[1]);
	table("layout-table", "doc", [
		[
			["Title bar", "标题栏"],
			[
				"44 high: name, show in Explorer, delete, undo, redo, presets, Export, window controls",
				"44 高：名称、在资源管理器中显示、删除、撤销、重做、预设、导出、窗口按钮",
			],
		],
		[
			["Preview toolbar", "预览工具栏"],
			[
				"40 high: aspect ratio, crop, snapshot (saves the frame at the playhead to the library as a screenshot, or copies it), shapes, preview quality, full-screen preview (F, Esc returns; Space plays, arrows step frames)",
				"40 高：宽高比、裁剪、快照（把播放头处的帧存进资源库成为截图，或复制它）、形状、预览画质、全屏预览（F 进入，Esc 返回；空格播放，方向键逐帧）",
			],
		],
		[
			["Preview", "预览"],
			["Flexible, about 674 × 379 at 16:9", "弹性，16:9 时约 674 × 379"],
		],
		[
			["Transport", "播放条"],
			[
				"44 high, under the preview and centred on it: clock, jump to start, play, jump to end, and preview speed at the right end (46 × 24, tinted when it is not 1x)",
				"44 高，在预览下方并与预览居中：时间码、跳到开头、播放、跳到结尾，右端是预览速度（46 × 24，不是 1x 时加底色）",
			],
		],
		[
			["Side panel", "侧边面板"],
			[
				"386 by default, dragged from its left edge up to 720 while the preview keeps 480 (arrow keys too), remembered and shared by its three tabs. A 40 high switcher (Style, Transcript, Clips) sits on top; Style is the 46 icon rail plus the inspector, Transcript and Clips use the full width. The editor always opens on Style, and Esc returns to it",
				"默认 386 宽，拖左边缘最宽到 720，预览至少保留 480（也可用方向键），三个页签共用并记住这个宽度。顶部是 40 高的切换条（样式、转写、片段）；样式页是 46 宽图标栏加检查器，转写和片段页用满整个宽度。编辑器总是从样式页打开，按 Esc 回到样式页",
			],
		],
		[
			["Timeline", "时间轴"],
			[
				"Full width, 260 by default, resized by the grip above it",
				"全宽，默认 260 高，用上方的手柄调整",
			],
		],
		[
			["Slate", "起始页"],
			[
				"Blank project only. Fills the player's place: the preview toolbar, preview, transport and side panel are not drawn, and the timeline is 260 high with the ruler and Add track only. Editor chrome, never rendered into an export",
				"仅空白项目。占据播放器的位置：预览工具栏、预览、播放条和侧边面板都不画，时间轴仍是 260 高，只有标尺和添加轨道。属于编辑器界面，不会画进导出",
			],
		],
	]);
	table("timeline-table", "doc", [
		[
			["Toolbar", "工具栏"],
			[
				"36 high: split, delete, add track, then timeline zoom on the right",
				"36 高：分割、删除、添加轨道，右侧是时间轴缩放",
			],
		],
		[
			["Video track", "视频轨"],
			[
				"58 high: filmstrip above an 18 px waveform, name chip top left with a sliders glyph when the clip has a Voice EQ. A cut shows an 18 px plus while the lane is hovered; a transition shows a 12 px diamond that opens its popover, and its two edges drag its length",
				"58 高：上方画面条，下方 18 px 波形，左上角名称，片段有人声 EQ 时名称后带滑块图标。鼠标在轨道上时切点显示 18 px 加号；有转场的切点显示 12 px 菱形，按它打开转场弹窗，拖它的两条边改时长",
			],
		],
		[
			["Audio track", "音频轨"],
			["44 high with a waveform", "44 高，带波形"],
		],
		[
			["Canvas clip", "画布片段"],
			[
				"The first clip added to a blank project, whatever its source, is named Canvas; later ones are Clip 2, Clip 3. It is the main clip track; video tracks sit under it in order once added (see Video tracks)",
				"空白项目里加入的第一个片段，不论来源，都叫“画布”；之后的叫片段 2、片段 3。它是主片段轨；添加后，视频轨按顺序排在它下面（见“视频轨”一节）",
			],
		],
		[
			["Thin tracks", "细轨道"],
			[
				"26 high: zoom, captions, text, shape, keyboard, style, image, mask, 3D, scene",
				"26 高：缩放、字幕、文字、形状、按键、样式、图片、遮罩、3D、场景",
			],
		],
		[
			["Segment colours", "段落颜色"],
			[
				"The track_* tokens, with white text at 4.5:1 or better",
				"track_* token，白字对比度不低于 4.5:1",
			],
		],
		[
			["Selected", "选中"],
			[
				"2 px foreground edge with a trim bar at each end",
				"2 px 前景色描边，两端有修剪手柄",
			],
		],
		[
			["Filmstrip", "画面条"],
			[
				"One keyframe about every two seconds (at most 180 per recording), decoded in the background; a muted clip shows it at half opacity",
				"约每两秒取一个关键帧（每段录制最多 180 帧），在后台解码；静音片段的画面条为半透明",
			],
		],
		[
			["Chapter marks", "章节标记"],
			[
				"On the ruler: a 2 px line with an 8 px square head in muted foreground. Chapter marks on the timeline toolbar opens the list: click a row to jump there, rename, move to the playhead or delete (Undo stays in the list until the next change), and Split at marks. M adds one at the playhead, Shift+↑/↓ walk them",
				"在标尺上：2 px 竖线加 8 px 方头，用次要前景色。时间轴工具栏的“章节标记”打开列表：点一行跳过去，可重命名、移到播放头或删除（删除后列表里留着“撤销”，直到下一次改动），底部“在章节标记处分割片段”。M 在播放头处加一个，Shift+↑/↓ 逐个跳",
			],
		],
		[
			["Gutter", "轨道名"],
			["96 wide: icon and track name", "96 宽：图标和轨道名"],
		],
	]);
	const states = [
		[
			["Loading", "加载中"],
			[
				"Skeletons for preview, inspector and timeline. Input is blocked; closing still works.",
				"预览、检查器和时间轴显示骨架。输入被阻止，仍可关闭。",
			],
		],
		[
			["Preparing", "准备中"],
			[
				"A veil covers the timeline past the playable frontier. Playback and seeking work once ready.",
				"可播放范围之后的时间轴盖一层遮罩，就绪后可以播放和拖动。",
			],
		],
		[
			["Couldn't open", "打不开"],
			[
				'"Couldn\'t open this recording. Its project files may be damaged." with Details and Export logs.',
				"“打不开这个录制，项目文件可能已损坏。”并提供详情和导出日志。",
			],
		],
		[
			["Saving", "保存"],
			[
				"Autosave, no indicator. Closing flushes first; a failed flush keeps the window open and says the recording is retained.",
				"自动保存，不显示状态。关闭前先写入；写入失败时窗口保持打开，并提示录制已保留。",
			],
		],
		[
			["Empty tracks", "空轨道"],
			[
				"Each lane says how to add its first segment. Zoom offers Add zooms automatically; 3D offers Auto scene. A recording with saved key presses but no keyboard segments shows the keyboard lane with Generate keyboard segments, which reads Generating… until the segments land, and Add keys for hand-made keys; with no saved presses the lane stays hidden. No clips yet draws TICK.",
				"每条轨道说明如何添加第一段。缩放提供自动添加，3D 提供自动场景。录制保存了按键、但还没有按键片段时，按键轨道显示“生成按键片段”，生成期间显示“正在生成…”，片段出现后消失，旁边是手动按键用的“添加按键”；没有保存按键时不显示这条轨道。“还没有片段”画 TICK。",
			],
		],
		[
			["Empty video track", "空视频轨"],
			[
				"The row shows Add clip. The preview keeps Main as it was and the new track's picture, bottom right, shows the background with Add clip. Pick Empty video track in the view row.",
				"这一行显示“添加片段”。预览里主轨照旧，新轨在右下角的画面显示背景和“添加片段”。在视图行选“视频轨为空”。",
			],
		],
		[
			["Manual captions", "手动字幕"],
			[
				"With Position set to Manual, the caption on the preview is a canvas box: drag it with centre, thirds and safe-margin guides, or nudge it with the arrow keys (Shift for 10 px). Horizontal and vertical position take a typed percentage; Reset position returns it to bottom centre.",
				"位置设为手动时，预览里的字幕是画布上的一个框：拖动时有中线、三分线和安全边距参考线，也可以用方向键微调（按住 Shift 一次 10 px）。水平和垂直位置可以直接输入百分比，“重置位置”回到底部居中。",
			],
		],
		[
			["No speech", "没有语音"],
			[
				'Captions › Transcription says "No speech found in this recording" in muted text under Regenerate captions. It is not an error; regenerating clears it.',
				"字幕 › 转写在“重新生成字幕”下方用次要文字显示“此录制内容中未发现语音”。这不是错误，重新生成后消失。",
			],
		],
		[
			["Recommended model updated", "推荐模型已更新"],
			[
				'Someone with the old Recommended download sees "Recommended model updated" and why it is worth it above the download button.',
				"装着旧版推荐模型的用户会在下载按钮上方看到“推荐模型已更新”和更新的理由。",
			],
		],
		[
			["Export finished", "导出完成"],
			[
				"Blue completion bar with ALL_SET, Open file and Back to editor.",
				"蓝色完成横条加 ALL_SET，打开文件和返回编辑器。",
			],
		],
		[
			["Blank project slate", "空白项目起始页"],
			[
				"Pick Blank project in the view row. The slate shows until the first edit: Add clips (a menu that lists its sources and can grow), then Add text, Add music, Add an image. Files dropped on it are imported by kind; dragging over it gives it an accent border. Export stays off. The first edit fades it out and eases in the panel and timeline, instantly with reduced motion; it never comes back.",
				"在视图行选“空白项目”。起始页一直显示到第一次编辑：添加片段（菜单列出各个来源，以后可以加）、添加文字、添加音乐、添加图片。拖入的文件按类型导入；拖到上面时边框变成强调色。导出保持关闭。第一次编辑后它淡出，面板和时间轴缓入，减少动态效果时直接切换，之后不再出现。",
			],
		],
		[
			["Slate notices", "起始页提示"],
			[
				"One line under the list: Drop a video, image or sound file to add it, for a file that is none of those; Couldn't add that sound file. Try another file., when the sound cannot be read. Either goes at the next try. Choosing an Untitled project under From a recording says This project has no recording to add as a clip and adds nothing.",
				"列表下方一行：拖入的文件不是视频、图片或声音时提示“拖入视频、图片或声音文件来添加”；声音读不了时提示“无法添加这个声音文件。换一个文件再试。”，下一次操作后消失。在“来自录制”里选未命名项目时提示“这个项目里没有可添加的录制”，不添加任何内容。",
			],
		],
		[
			["Looks", "风格"],
			[
				"Presets menu › Looks: eight live miniatures, four across, name under each and a sentence in its tooltip. Pointing at one shows it on the video without saving or an undo step, and leaving puts the project back; an edit made meanwhile keeps the edit and ends the preview. A click applies it as one undo step. The card of the look the project still matches is outlined.",
				"预设菜单 › 风格：八张实时缩略卡，每行四张，名称在卡下，一句说明在提示里。指到一张上，视频里就显示它，不保存也没有撤销步骤，移开后项目恢复原样；期间做了编辑，会保留编辑并结束预览。点击应用，算一个撤销步骤。项目仍与某个风格一致时，那张卡有强调色描边。",
			],
		],
		[
			["Caption on the preview", "预览里的字幕"],
			[
				"A caption at any placement takes hover and click where it is drawn and shows a box with corner handles when selected. Dragging the box moves it and switches Placement to Manual at that spot; dragging a corner handle scales the text within the Size slider's 12 to 100. Select a caption to see it.",
				"任何位置的字幕都在画出来的地方响应悬停和点击，选中后显示带四角手柄的框。拖动框移动字幕，并把位置切成手动；拖四角手柄在大小滑块的 12 到 100 范围内缩放。选中一条字幕就能看到。",
			],
		],
		[
			["Add captions offer", "添加字幕提示"],
			[
				"After Transcribe in the Transcript tab, when the video shows no captions, a slim strip above the words asks Add captions to your video? with Add captions and Not now. Either button dismisses it, and it does not come back. Pick No transcript yet, set Captions off, then Transcribe.",
				"在转写页按“转写”之后，如果视频没有显示字幕，文字上方出现一条窄条：“要给视频添加字幕吗？”，有“添加字幕”和“以后再说”。按哪个都会收起，之后不再出现。可在视图行选“还没有转写”、字幕未开启，再按“转写”。",
			],
		],
	];
	renderVtDocs();
	document.getElementById("states-grid").innerHTML = states
		.map(
			([h, b]) =>
				`<div class="card"><h3>${L(h[0], h[1])}</h3><p>${L(b[0], b[1])}</p></div>`,
		)
		.join("");
	table("inv", "doc", [
		[
			[
				"Source: desktop, wallpaper, image, color, gradient, animated",
				"来源：桌面、壁纸、图片、纯色、渐变、动态",
			],
			["Background", "背景"],
		],
		[
			["Background blur", "背景模糊"],
			["Background", "背景"],
		],
		[
			[
				"Frame style, theme, URL or window title",
				"外框样式、主题、网址或窗口标题",
			],
			["Screen (was a preview toolbar popover)", "画面（原在预览工具栏弹窗）"],
		],
		[
			[
				"Padding, rounding, corner style, motion blur, shadow, border, notch, color correction",
				"内边距、圆角、圆角样式、运动模糊、阴影、描边、刘海、调色",
			],
			["Screen (was Background)", "画面（原在背景）"],
		],
		[
			[
				"Camera, audio, cursor, keyboard, captions settings",
				"摄像头、音频、光标、按键、字幕设置",
			],
			["Their own tabs, unchanged", "各自页面，不变"],
		],
		[
			[
				"Clips: list, reorder, rename, delete, record a new clip, import",
				"片段：列表、排序、重命名、删除、录制新片段、导入",
			],
			["Side panel › Clips", "侧边面板 › 片段"],
		],
		[
			[
				"Zoom, text, caption, keyboard, audio, mask, scene, 3D shot, image, style segments",
				"缩放、文字、字幕、按键、音频、遮罩、场景、3D 镜头、图片、样式段落",
			],
			[
				"Inspector when selected, from any side panel tab (the panel switches to Style); Tab to a track, Enter or Left/Right selects an existing segment",
				"选中后在检查器，在侧边面板的任何页签都一样（面板会切到样式页）；Tab 到轨道，Enter 或左右键选择已有段落",
			],
		],
		[
			["Audio library", "音频库"],
			["Inspector, from an audio segment", "检查器，从音频段落进入"],
		],
		[
			[
				"Clip speed, volume, mute, pitch, hide cursor, Voice EQ, transition, split, merge, rename, delete before or after the playhead, delete",
				"片段速度、音量、静音、音调、隐藏光标、人声 EQ、转场、分割、合并、重命名、删除播放头前后部分、删除",
			],
			[
				"Clip menu (also from Clips › Clip options)",
				"片段菜单（也可从片段页的片段选项打开）",
			],
		],
		[
			[
				"Transitions: twelve kinds (cross dissolve, dip to black or white, push and wipe in four directions, zoom), duration, remove",
				"转场：十二种（交叉溶解、黑场或白场过渡、四个方向的推入和擦除、缩放）、时长、移除",
			],
			[
				"Transition popover, 324 wide above the cut. Opened by the plus at a cut (adds a 0.5 s cross dissolve first), the diamond, or Transition in the clip menu. Dragging a clip onto the one before it makes one too",
				"转场弹窗，324 宽，在切点上方。按切点的加号（先加一个 0.5 s 的交叉溶解）、菱形或片段菜单里的“转场”打开。把片段拖到前一个片段上也会生成转场",
			],
		],
		[
			[
				"Voice EQ: presets (off, natural, clear, warm, bright, broadcast), curve with five points, frequency, gain and Q per band, de-click",
				"人声 EQ：预设（关闭、自然、清晰、温暖、明亮、广播）、五个控制点的曲线、每个频段的频率、增益和 Q、去口水音",
			],
			[
				"Audio › Voice EQ. It applies to all clips, or to the selected clip (Voice EQ in the clip menu goes there). Off shows the presets only. A changed curve selects no preset. Drag a point, scroll over it to widen or narrow it, double-click to reset it",
				"音频 › 人声 EQ。应用于所有片段，或选中的那个片段（片段菜单里的“人声 EQ”会跳到这里）。关闭时只显示预设。改过曲线后不选中任何预设。拖动控制点，在点上滚动改变宽度，双击重置",
			],
		],
		[
			["Preview speed: 0.5x to 3x", "预览速度：0.5x 到 3x"],
			[
				"Transport, right end; < and > step it. Remembered between projects; audio keeps its pitch. Preview only: exports are unchanged",
				"播放条右端；< 和 > 逐档调整。换项目也记住；声音保持音调。只影响预览，导出不变",
			],
		],
		[
			[
				"Transcript: click a word to jump to it, select words and cut them from the video, restore cut words, find, cut all matches",
				"转写：按一个词跳到那里，选中若干词从视频里剪掉，恢复剪掉的词，查找，剪掉全部匹配",
			],
			[
				"Side panel › Transcript. Drag or Shift-click selects; the footer shows the selection with Cut or Restore (Delete). Cut words stay, struck through; the word at the playhead is underlined",
				"侧边面板 › 转写。拖动或 Shift 加点击来选择；底部显示选中内容和“剪掉”或“恢复”（Delete）。剪掉的词保留并加删除线；播放头所在的词有下划线",
			],
		],
		[
			[
				"Clean up: filler words by kind, each one reviewed and heard before it goes; pauses longer than a length, shortened to another",
				"清理：按类别列出语气词，每一处都能先看先听再移除；长于某个时长的停顿，缩短到另一个时长",
			],
			[
				"Transcript › Clean up, two tabs. Filler words are underlined in the text while it is open",
				"转写 › 清理，两个页签。打开时正文里的语气词带虚线下划线",
			],
		],
		[
			[
				"Transcript keys and clicks: double-click selects a sentence, triple-click a paragraph, Ctrl+A all; Ctrl+C copies; Enter plays the selection; Delete or Backspace cuts; pressing a cut word restores its whole run",
				"转写的按键和点击：双击选一句，三击选一段，Ctrl+A 全选；Ctrl+C 复制；Enter 播放选中部分；Delete 或 Backspace 剪掉；按一个已剪掉的词恢复它所在的整段",
			],
			["Transcript text", "转写正文"],
		],
		[
			[
				"Transcript states: not transcribed yet (one line and Transcribe, which reads Transcribing… while it runs), no audio to transcribe, model not downloaded (Download with a percentage)",
				"转写的状态：还没有转写（一行说明和“转写”按钮，进行中显示“正在转写…”）、没有可转写的音频、模型未下载（“下载”并显示百分比）",
			],
			["Transcript tab, in place of the text", "转写页，占正文的位置"],
		],
		[
			[
				"Cuts that could not be made (they touch a transition, a full-screen text holds the frame, or it is the last clip) and cut words that cannot be restored from here",
				"没能剪掉的地方（碰到转场、全屏文字定住了画面，或者是最后一个片段），以及在这里恢复不了的已剪掉的词",
			],
			[
				"One line in the transcript footer, saying what was skipped and what to do",
				"转写底部的一行，说明跳过了什么、接下来怎么做",
			],
		],
		[
			[
				"Filler word kinds: hesitations (um, uh, 嗯, 呃), filler phrases (you know, 那个, 就是), repeated words, false starts",
				"语气词类别：迟疑音（um、uh、嗯、呃）、口头禅（you know、那个、就是）、重复词、改口",
			],
			[
				"Clean up › Filler words: one chip per kind with its count; examples in each chip's tooltip",
				"清理 › 语气词：每类一个带数量的标签，例子在标签的提示里",
			],
		],
		[
			[
				"Voice EQ scope: all clips, one clip, several selected clips, clips with different settings",
				"人声 EQ 的范围：所有片段、一个片段、选中的多个片段、设置不一致的片段",
			],
			[
				"The tag beside Applies to: All clips, Clip 2, 3 clips, or Mixed (a change then applies to all of them). A changed curve adds a Custom tag and selects no preset",
				"“应用于”旁的标签：所有片段、片段 2、3 个片段，或“不一致”（这时改动会应用到全部）。改过曲线后多一个“自定义”标签，不选中任何预设",
			],
		],
		[
			[
				"Style preset feedback: applied to all, used for new items, a font that is not installed, a failed save",
				"样式预设的反馈：已应用到全部、已用于新内容、字体未安装、保存失败",
			],
			[
				"The menu row turns to a check for the first two; a warning glyph on the style preset's row with the fallback font in its tooltip; \"Couldn't save style presets. Try again.\" as an error message",
				"前两种是菜单行变成对勾；字体未安装时样式预设那一行有警告图标，提示里写替代字体；保存失败时提示“无法保存样式预设。再试一次。”",
			],
		],
		[
			["Show filler words in captions", "在字幕里显示语气词"],
			["Captions › Transcription", "字幕 › 转写"],
		],
		[
			[
				"Style presets: apply, save, update, set as default, reorder, rename, delete, apply to all, use for new items",
				"样式预设：应用、保存、更新、设为默认、排序、重命名、删除、应用到全部、用于新内容",
			],
			[
				"The style preset button at the top of the text, mask, style segment and shape inspectors and of Captions › Style. It names the style preset in use, or Custom style. Each row's arrow opens its own menu",
				"文字、遮罩、样式段落和形状检查器顶部，以及字幕 › 样式顶部的样式预设按钮。按钮上是正在用的样式预设名，或“自定义样式”。每一行的箭头打开它自己的菜单",
			],
		],
		[
			[
				"Shapes: arrow, line, rectangle, ellipse, highlight, step",
				"形状：箭头、直线、矩形、椭圆、高亮、步骤",
			],
			[
				"Shapes on the preview toolbar arms a tool: drag on the preview to draw, click to place one, Esc to stop. Shapes live on the Shape track and are moved and resized on the preview; a line has a handle at each end, a box has eight",
				"预览工具栏的“形状”选好工具后：在预览上拖动来画，点击直接放一个，Esc 结束。形状在形状轨道上，在预览里移动和调整大小；直线两端各有一个手柄，方框有八个",
			],
		],
		[
			["Chapter marks", "章节标记"],
			[
				"Timeline ruler; Chapter marks list on the timeline toolbar",
				"时间轴标尺；时间轴工具栏的章节标记列表",
			],
		],
		[
			["Aspect ratio, crop, preview quality", "宽高比、裁剪、预览画质"],
			["Preview toolbar", "预览工具栏"],
		],
		[
			["Play, jump to start or end, clock", "播放、跳到首尾、时间码"],
			[
				"Transport; Home and End ported from upstream",
				"播放条；Home 和 End 从上游移植",
			],
		],
		[
			[
				"Split, delete, add track, timeline zoom",
				"分割、删除、添加轨道、时间轴缩放",
			],
			["Timeline toolbar (was the transport)", "时间轴工具栏（原在播放条）"],
		],
		[
			[
				"Canvas boxes, snapping guides, lock messages, arrow-key nudging",
				"画布选框、吸附参考线、锁定提示、方向键微调",
			],
			["Preview, unchanged", "预览，不变"],
		],
		[
			[
				"Trim, move, range select, gutter reorder, ruler scrub, minimap, snapping, follow playback",
				"修剪、移动、范围选择、轨道拖动排序、标尺拖动、小地图、吸附、跟随播放",
			],
			["Timeline, unchanged", "时间轴，不变"],
		],
		[
			["Presets", "预设"],
			["Title bar", "标题栏"],
		],
		[
			["New blank project", "新建空白项目"],
			[
				"File menu › New blank project, and the library toolbar's New menu (plus button beside Import, one item: Blank project). Both make an Untitled Studio project with no recording and open it in the editor on the slate. The File menu has no picture on this page. In the library it is an ordinary project card named Untitled",
				"文件菜单 ›“新建空白项目”，以及资源库工具条的“新建”菜单（导入旁的加号按钮，一项：空白项目）。两处都新建一个没有录制的“未命名”工作室项目，并在编辑器里打开起始页。文件菜单在这张页面上没有画面。在资源库里它是普通的项目卡片，名称“未命名”",
			],
		],
		[
			["Add clips", "添加片段"],
			[
				"Slate and Clips tab: Add clips opens a list of sources, today From a recording and From an MP4 file; images go in with Add an image. From a recording lists library projects; an Untitled blank project is refused with This project has no recording to add as a clip. Each video track's own Add clip menu offers the same two sources",
				"起始页和片段页：“添加片段”打开来源列表，目前是“来自录制”和“来自 MP4 文件”；图片用“添加图片”。“来自录制”列出资源库项目；选“未命名”的空白项目会被拒绝，提示“这个项目里没有可添加的录制”。每条视频轨自己的“添加片段”菜单提供同样的两个来源",
			],
		],
		[
			["Video tracks: add any number, remove", "视频轨：添加任意多条、移除"],
			[
				"Add track › Video track adds one more each time; each row header menu has Remove video track",
				"添加轨道 › 视频轨每次多加一条；每条轨道名的菜单里有“移除视频轨”",
			],
		],
		[
			[
				"Video track clips: from a recording or an MP4 file, move, trim, delete, mute, volume",
				"视频轨片段：来自录制或 MP4 文件、移动、修剪、删除、静音、音量",
			],
			[
				"Video track rows: Add clip menu, bars on the row, Video track clip inspector",
				"视频轨行：“添加片段”菜单、行上的条、视频轨片段检查器",
			],
		],
		[
			[
				"Layouts: eight kinds, Free, With, divider, inset size and corner, transitions, project layout",
				"布局：八种、自由、搭配、分隔线、画中画大小和角落、过渡、项目布局",
			],
			[
				"Layout lane, its header for the project layout, and the Layout inspector, with the divider handle on the preview",
				"布局轨、轨道名打开的项目布局，以及布局检查器，预览上有分隔线手柄",
			],
		],
		[
			[
				"Picture position: move and resize on the canvas",
				"画面位置：在画布上移动和缩放",
			],
			[
				"Preview: drag a picture's name chip to move it, its corner handles to resize it",
				"预览：拖动画面的名称标签来移动，拖四角手柄来缩放",
			],
		],
		[
			[
				"Per-picture framing: fill or fit, zoom, pan, reset",
				"每个画面的取景：填充或适应、缩放、平移、重置",
			],
			[
				"Layout, Video track and clip inspectors (Main framing, Video 1 framing); drag and scroll inside a picture on the preview",
				"布局、视频轨和片段检查器（主轨取景、视频 1 取景）；在预览的画面里拖动和滚轮",
			],
		],
		[
			["Per-track audio: mute and volume", "每条轨道的音频：静音和音量"],
			[
				"Audio tab, groups Clip track and one per video track; Track audio in the Video track inspector",
				"音频页，片段轨和每条视频轨各一组；视频轨检查器里的轨道音频",
			],
		],
		[
			["Start from two clips in a blank project", "从空白项目的两个片段开始"],
			["Slate › Compare clips", "起始页 › 对比片段"],
		],
		[
			["Looks: what one sets", "风格会改什么"],
			[
				"Background, padding, rounding, shadow, border, frame, how zooms move, the cursor's style, and the caption style when the project has captions. Timeline, camera, audio and everything else stay as they are. Smooth Demo, Mac Native, Midnight, Minimal, Launch Day, Tutorial, Web Product, Retro Desk",
				"背景、内边距、圆角、阴影、描边、外框、缩放的运动方式、光标样式，以及项目有字幕时的字幕样式。时间轴、摄像头、音频和其他一切保持不变。平滑演示、原生 Mac、午夜、极简、发布日、教程、网页产品、复古桌面",
			],
		],
		[
			["Caption style Soft", "字幕样式“柔和”"],
			[
				"Captions › Style › the tile Soft: a rounded charcoal card with a soft shadow, its sentence in the tile's tooltip. New projects start with it; a project saved earlier keeps the style it was saved with",
				"字幕 › 样式 ›“柔和”图块：圆角炭灰色卡片，带柔和阴影，说明写在图块的提示里。新项目默认使用；之前保存的项目保持保存时的样式",
			],
		],
		[
			["Caption style button", "字幕样式按钮"],
			[
				"In the header of a selected caption's inspector, before Delete: opens the Captions tab scrolled to its Style block",
				"选中字幕的检查器头部，在“删除”之前：打开字幕页并滚动到样式组",
			],
		],
		[
			["Mask style: Blur, Pixelate, Solid", "遮罩样式：模糊、像素化、纯色"],
			[
				"Mask inspector. New masks start in Solid, which covers its whole box; Amount belongs to Blur and Pixelate and is hidden for Solid",
				"遮罩检查器。新遮罩默认是纯色，盖住整个框；强度只属于模糊和像素化，选纯色时隐藏",
			],
		],
		[
			[
				"Export options, estimates, progress, cancel, finished, failed (Details and Export logs)",
				"导出选项、估算、进度、取消、完成、失败（详情和导出日志）",
			],
			["Export page", "导出页"],
		],
		[
			[
				"GIF export: Low, Medium and High quality, 5 to 30 FPS, 480p to 1080p; the preview shows the frame at the chosen quality",
				"GIF 导出：低、中、高三档画质，5 到 30 帧/秒，480p 到 1080p；预览按所选画质显示画面",
			],
			["Export page", "导出页"],
		],
		[
			[
				"Export only one clip: split around the stretch you want, then choose Export this clip from its menu, or select it and press Export. Range appears on the export page for MP4 and GIF alike",
				"只导出一个片段：在想要的那一段两头分割，然后在片段菜单里选“导出这个片段”，或者选中它再按“导出”。导出页会出现“范围”，MP4 和 GIF 都能用",
			],
			["Clip menu, export page", "片段菜单、导出页"],
		],
		[
			["Turbo export", "Turbo 导出"],
			[
				"macOS only upstream; added with the macOS work",
				"上游仅 macOS，随 macOS 工作加入",
			],
		],
		[
			["Disabled Captions pill in the header", "标题栏禁用的字幕胶囊"],
			["Removed: it never did anything", "移除：它没有任何作用"],
		],
		[
			[
				"Download captions as SubRip (.srt) or WebVTT (.vtt)",
				"把字幕下载为 SubRip (.srt) 或 WebVTT (.vtt)",
			],
			[
				"Transcript header, the download button. Times follow the captions as they show after cuts and speed changes. A line under the header names the saved file",
				"转写页头部的下载按钮。时间按剪辑和变速之后屏幕上显示的字幕计算。头部下方一行写出保存的文件名",
			],
		],
		[
			["Generate keyboard segments", "生成按键片段"],
			[
				"Keyboard › Generate keyboard segments, and the empty keyboard lane when the recording saved key presses. The lane's line has a tooltip with what it does",
				"按键 › 生成按键片段；录制保存了按键时，也在空的按键轨道上。轨道上那句话的提示说明它做什么",
			],
		],
		[
			["Key style and theme", "按键样式和主题"],
			[
				"Keyboard › Key style: Classic, macOS, Windows or Mechanical keycaps, in a Light, Dark or Retro theme. Projects saved before this keep the Classic labels",
				"按键 › 按键样式：经典、macOS、Windows 或机械键帽，浅色、深色或复古主题。以前保存的项目保持经典标签",
			],
		],
		[
			["Show typing", "显示打字"],
			[
				"Keyboard, under Show keyboard. On by default for old projects; turn it off to keep only shortcuts and special keys",
				"按键页，显示按键下面。旧项目默认开启；关闭后只保留快捷键和特殊键",
			],
		],
		[
			["Type keys", "打字按键"],
			[
				"Keyboard › Type keys, and Add keys on the empty keyboard lane, which opens it with the playhead as the start. Text splits into words, keys or sentences; the new segment is selected on the lane and its keys edit in the inspector",
				"按键 › 打字按键，以及空按键轨道上的“添加按键”，它会打开这一页，从播放头开始。文字按词、按键或按句拆分；新片段在轨道上被选中，按键在检查器里编辑",
			],
		],
		[
			["Key sounds and click sounds", "按键声音和点击声音"],
			[
				"Keyboard › Key sounds (four packs, volume; tapping a pack plays it once) and Cursor › Click sounds (Mouse or Trackpad, volume). Off for every project; the export carries the same sounds",
				"按键 › 按键声音（四种音色和音量，点按音色会试听一次）和光标 › 点击声音（鼠标或触控板，音量）。所有项目默认关闭；导出带有同样的声音",
			],
		],
		[
			["Show captions", "显示字幕"],
			[
				"Captions › top of Transcription, only when the recording has a transcript but captions are off. Turns the caption lane and captions back on without generating again",
				"字幕 › 转写组顶部，只在已有转写但字幕未开启时出现。重新打开字幕轨和字幕，不必再生成",
			],
		],
		[
			["Add a caption at the playhead", "在播放头处添加字幕"],
			[
				"Transcript header, the plus button, and the empty caption lane. The new caption is selected with its text ready to type; when the playhead is inside a caption the header says there is no room",
				"转写页头部的加号按钮，以及空的字幕轨。新字幕会被选中，文字可直接输入；播放头在已有字幕内时，头部提示放不下",
			],
		],
		[
			["Correct a transcript word", "修正转写里的词"],
			[
				"Double-click the word in Transcript. Enter saves, Esc cancels, Tab saves and moves to the next word. The caption keeps its timing",
				"在转写页双击这个词。Enter 保存，Esc 取消，Tab 保存并跳到下一个词。字幕时间不变",
			],
		],
		[
			["Padding style: proportional or even", "内边距样式：按比例或四边等宽"],
			[
				"Screen › Layout, under Padding. Even gives the same width on all four sides; corner drags on the preview and style segments follow it",
				"画面 › 布局，在内边距下方。四边等宽让四边留白相同；预览里拖角和样式片段都跟随它",
			],
		],
		[
			["Start zooms early", "提前开始缩放"],
			[
				"Zoom inspector › All zooms. It applies to every zoom in the project, so it sits apart from the selected zoom's own rows",
				"缩放检查器 › 全部缩放。它作用于项目里的每个缩放，所以和所选缩放自己的行分开",
			],
		],
		[
			["Follow hover highlights", "跟随悬停高亮"],
			[
				"Cursor tab, above Smooth movement. On for new projects; a project saved earlier keeps it off",
				"光标页，在平滑移动上方。新项目默认打开；之前保存的项目保持关闭",
			],
		],
		[
			["Zooms for new recordings", "为新录制自动添加缩放"],
			[
				"Settings › Studio › Auto zoom on clicks, unchanged. The editor's empty zoom lane still offers Add zooms automatically",
				"设置 › 工作室 › 点击时自动缩放，不变。编辑器的空缩放轨仍提供自动添加",
			],
		],
		[
			[
				"Export the screen, camera, microphone or system audio on their own",
				"单独导出屏幕、摄像头、麦克风或系统声音",
			],
			[
				"Export › Format › Tracks. One switch per track with its file type; the totals count files; the button is off until one track is chosen. Saved to a folder, so there is no clipboard destination. Studio recordings only",
				"导出 › 格式 › 分轨。每条轨道一个开关，旁边是文件类型；统计显示文件数；一条都没选时按钮不可用。保存到文件夹，所以没有剪贴板目的地。仅工作室录制",
			],
		],
		[
			["Export the sound alone as MP3 or WAV", "只把声音导出为 MP3 或 WAV"],
			[
				"Export › Format › Audio, for any project",
				"导出 › 格式 › 音频，任何项目都可用",
			],
		],
		[
			["Enhance quality", "增强画质"],
			[
				"Export, a switch under Optimize file size; the export time grows with it. In the editor, Enhance on the preview toolbar shows the paused frame enhanced and turns the same switch on; Compare appears beside it and shows the original while held",
				"导出页，在优化文件大小下方的开关；打开后导出时间变长。编辑器里，预览工具栏的增强显示暂停画面增强后的效果，并打开同一个开关；旁边出现对比，按住时显示原画面",
			],
		],
		[
			["Audio only recording in the editor", "编辑器里的仅音频录制"],
			[
				"The preview shows Audio only with Export audio and Add visuals. Add visuals opens Background › Visuals: Show visuals, a style (bars, wave, circle) and a size. Screen, Camera, Cursor and Keyboard tabs and the zoom lane are not shown. Without visuals, Export offers Audio only",
				"预览显示仅音频，带导出音频和添加视觉效果。添加视觉效果打开背景 › 视觉效果：显示开关、样式（柱状、波形、圆环）和大小。画面、摄像头、光标、按键页和缩放轨不显示。没有视觉效果时，导出只提供音频",
			],
		],
	]);
};
shell({
	here: "editor",
	depth: 1,
	sections: [
		["live", "Editor", "编辑器"],
		["video-tracks", "Video tracks", "视频轨"],
		["layout", "Layout", "布局"],
		["timeline", "Timeline", "时间轴"],
		["states", "Other states", "其他状态"],
		["inventory", "Where everything went", "功能位置"],
	],
});
document.documentElement.style.setProperty(
	"--filmstrip",
	`url("data:image/svg+xml,${encodeURIComponent(scene)}")`,
);
renderDocs();
onChange(() => {
	S.tx.sel = null;
	S.tx.keep.clear();
	renderDocs();
	render();
});
render();
