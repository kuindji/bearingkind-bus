// spec §17.1 lupe-mail, with ctx.remainingMs() first so the host can timestamp the handler start
export default {
    async dispatch(event, ctx) {
        ctx.remainingMs();
        if (event.source.participant !== "com.bearingkind.gmailtray") return;
        const { fromAddress, domainAuth, threadId } = event.payload;
        if (fromAddress !== "lupe@example.com" || domainAuth !== "pass") return;
        await ctx.wake({ participant: "dev.taskflow", entry: "agent.run" }, {
            project: "inbox",
            prompt: `Read Gmail thread ${threadId} and create a TaskTray task for it.`,
            label: "Mail from Lupe",
        });
    },
};
