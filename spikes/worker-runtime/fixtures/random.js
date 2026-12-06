export default {
    dispatch(event, ctx) {
        ctx.log("info", `random=${Math.random()} now=${Date.now()} crypto=${typeof globalThis.crypto} structuredClone=${typeof structuredClone} TextEncoder=${typeof TextEncoder} URL=${typeof URL} setTimeout=${typeof setTimeout}`);
    },
};
