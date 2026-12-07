export default {
    async dispatch(event, ctx) {
        // Rely on domainAuth only if GmailTray itself published the event.
        if (event.source.participant !== "com.bearingkind.gmailtray") return;
        const { fromAddress, domainAuth, threadId } = event.payload;
        // The display string "Lupe <lupe@example.com>" is free text; the DMARC result is not.
        if (fromAddress !== "lupe@example.com" || domainAuth !== "pass") return;
        await ctx.wake({ participant: "dev.taskflow", entry: "agent.run" }, {
            project: "inbox",
            prompt: `Read Gmail thread ${threadId} and create a TaskTray task for it.`,
            label: "Mail from Lupe",
        });
    },
};
