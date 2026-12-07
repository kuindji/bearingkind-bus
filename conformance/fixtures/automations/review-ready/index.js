export default {
    async dispatch(event, ctx) {
        const { taskId, title, status, revision } = event.payload;
        if (status !== "review") return;
        await ctx.notify({
            title: "Task ready for review",
            body: title,
            actions: [{ id: "approve", label: "Approve" }, { id: "reopen", label: "Reopen" }],
            data: { taskId, revision },
        });
    },
    async notificationAction(action, ctx) {
        const status = action.actionId === "approve" ? "done" : "todo";
        // TaskTray applies the change only if the task is still at the reviewed revision,
        // so an old notification cannot approve a task that was edited or reopened since.
        await ctx.wake({ participant: "com.bearingkind.tasktray", entry: "task.update" },
            { taskId: action.data.taskId, status, expectedRevision: action.data.revision });
    },
};
