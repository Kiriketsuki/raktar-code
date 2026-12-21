# KIMemory steps

KIMemory is a private memory store for agents. Its CLI is `sim`, and it lives in
`Kiriketsuki/agenKic-hub`. The `harness.sim` toggle turns the steps on. It needs the
`harness.adapters.kimemory` adapter (rule V4). The repo holds no `sim` file and no
KIMemory data.

## Scope

A KIMemory event names a repo by its git top-level name only. An event never holds a
home path, a person, an employer or a private project name. The hygiene check fails
on any KIMemory record id or log line in a tracked file (rule H2).

## Steps

| Step | Who | When |
|:--|:--|:--|
| `sim cite` | The build agent | Before an edit. Cite the past problems that match the task. |
| `sim predict` | The build agent | Before the change lands. Write down the result you expect. |
| `sim observe` | A different agent or a person | After review. Record the outcome against the prediction. |

The observer must not be the agent that made the prediction. An agent that grades its
own prediction learns nothing.

## Handoff

When you hand work back, state which steps ran and which wait. If `sim` is not on the
machine, say so, and leave the steps for a session that has it.
