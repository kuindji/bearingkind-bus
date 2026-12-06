# 0003: Dropping the bootstrap port does not close App Sandbox's open channels

- **Finding:** the worker spike, F7. After a sandboxed worker dropped its bootstrap port (read back as cleared with `task_get_special_port`), it could still:
  - pass a sentinel to another sandboxed worker through a named pasteboard;
  - post a Darwin notification that another worker observed (a control that posted nothing observed nothing);
  - reach Launch Services.

  A worker spawned with no bootstrap port aborted at launch. That is consistent with App Sandbox initialization needing the port, but no crash report was collected.
- **Change:** §9.2, "What App Sandbox leaves open", now records the result in place of "the M1 prototype evaluates…". §19 item 3 drops the bootstrap port from its list of options. The v1 residual risk is unchanged.
- **Why:** the spec named an M1 evaluation whose result is now known. Other options stay open (distinct signing identities per worker pool, or a supported per-process profile), and each would need its own evidence for each channel.
- **Review:** Sol (gpt-6.2-sol). Sol's review (2026-12-06) narrowed the claim. The probe's read-back of the port kept a send right, so the result covers clearing the slot in the tested set-up. URL delivery and general pasteboard content were not tested. The cause of the abort at launch is unknown. §19 item 3 now requires any proposed isolation to show, channel by channel, what it closes. The spec text is the reviewed wording.
