export default {
    async dispatch(event, ctx) {
        const { taskId, attributes } = event.payload;
        if (!attributes.includes("agent")) return;
        await ctx.wake({ participant: "dev.taskflow", entry: "agent.run" }, {
            project: "inbox",
            prompt: `Work on TaskTray task ${taskId}. When done, move it to review.`,
            label: `Task ${taskId}`,
        });
    },
};
