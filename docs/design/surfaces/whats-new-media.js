const params = new URLSearchParams(location.hash.slice(1));
const count = WN.scenes.length;
const index = Math.min(count, Math.max(1, Number(params.get("scene")) || 1)) - 1;
const scene = WN.build(document.getElementById("host"), index);
const state = { t: Number(params.get("t")) || 0, playing: false, once: false };
const fit = () => {
	scene.root.style.transform = `scale(${innerWidth / WN.width})`;
};
const send = (message) => {
	if (parent !== window) parent.postMessage({ wn: true, index, ...message }, "*");
};
const settle = async () => {
	scene.seek(state.t);
	await Promise.all([400, 500, 600].map((weight) => document.fonts.load(`${weight} 16px Inter`, "Ctrl K Z 0123456789 frameever")));
	await document.fonts.ready;
	scene.seek(state.t);
	await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
};
window.__wn = {
	count,
	index,
	loop: scene.loop,
	settle,
	seek: (t) => {
		state.t = t;
		scene.seek(t);
	},
};
let last = 0;
const frame = (now) => {
	const dt = last ? now - last : 0;
	last = now;
	if (state.playing) {
		state.t += dt;
		if (state.t >= scene.loop) {
			state.t -= scene.loop;
			if (state.once) {
				state.t = 0;
				state.playing = false;
				send({ type: "ended" });
			} else send({ type: "loop" });
		}
		scene.seek(state.t);
		send({ type: "tick", t: state.t, loop: scene.loop });
	}
	requestAnimationFrame(frame);
};
addEventListener("message", (event) => {
	const data = event.data;
	if (!data?.wn) return;
	if (data.cmd === "play") {
		state.t = data.from ?? 0;
		state.once = Boolean(data.once);
		state.playing = true;
		last = 0;
	} else if (data.cmd === "pause") state.playing = false;
	else if (data.cmd === "resume") {
		state.playing = true;
		last = 0;
	} else if (data.cmd === "still") {
		state.playing = false;
		state.t = data.t ?? 0;
		scene.seek(state.t);
		send({ type: "tick", t: state.t, loop: scene.loop });
	}
});
addEventListener("resize", fit);
fit();
scene.seek(state.t);
if (params.has("live")) send({ type: "ready", loop: scene.loop });
requestAnimationFrame(frame);
