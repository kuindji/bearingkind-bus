export default {
    async dispatch(event, ctx) {
        const { subject, threadId } = event.payload;
        await ctx.wake({ participant: "com.bearingkind.tasktray", entry: "task.create" },
            { title: subject || "(no subject)", notes: Object.keys(event.payload).sort().join(",") });
    },
};
