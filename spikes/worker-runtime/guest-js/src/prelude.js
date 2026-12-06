// The JavaScript binding of spec §9.3, built over raw synchronous host functions.
(() => {
    const H = globalThis.__host;
    delete globalThis.__host;
    class BusError extends Error {
        constructor(code, message) { super(message ?? code); this.name = "BusError"; this.code = code; }
    }
    globalThis.BusError = BusError;
    const call = (r) => { const o = JSON.parse(r); if (o.err) throw new BusError(o.err.code, o.err.message); return o.ok; };
    const json = (v) => { const s = JSON.stringify(v); if (s === undefined) throw new TypeError("value is not JSON"); return s; };
    globalThis.__makeCtx = (act) => {
        const kv = {
            get: async (key) => call(H.kvGet(String(key))),
            list: async (o = {}) => call(H.kvList(json(o))),
        };
        const ctx = {
            remainingMs: () => H.remainingMs(),
            timeZone: H.timeZone(),
            utcOffsetMinutes: H.utcOffsetMinutes(),
            log: (level, message) => H.log(String(level), String(message)),
            kv,
        };
        if (act) {
            kv.set = async (key, value) => { call(H.kvSet(String(key), json(value))); };
            kv.delete = async (key) => { call(H.kvDelete(String(key))); };
            ctx.wake = async (t, payload, o) => ({ wakeId: call(H.wake(String(t.participant), String(t.entry), json(payload), o?.idempotencyKey ?? null)) });
            ctx.publish = async (topic, v, payload, o) => ({ eventId: call(H.publish(String(topic), v, json(payload), o?.expiresInMs ?? null)) });
            ctx.notify = async (n) => ({ notificationId: call(H.notify(json(n))) });
        }
        return Object.freeze(ctx);
    };
})();
