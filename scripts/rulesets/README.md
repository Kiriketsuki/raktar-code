# Rulesets

These files are the ruleset payloads for `Kiriketsuki/kTemplate`. No script applies them. The owner applies them after the merge of issue #24.

| File | Target | Rules |
|:-----|:-------|:------|
| `main.json` | the default branch | The `checks / checks` status must pass. The branch need not be up to date. Deletion and force-push are blocked |
| `tags.json` | `refs/tags/v*.*.*` | Deletion and update are blocked. The major tag `vX` stays out, so the release workflow can move it |

In both rulesets, actor id 5 is the repository admin role. That role can bypass the rules, so a history rewrite stays possible.

Apply one file:

```sh
gh api -X POST repos/Kiriketsuki/kTemplate/rulesets --input scripts/rulesets/main.json
```

Check the result:

```sh
gh api repos/Kiriketsuki/kTemplate/rulesets
```

The files hold no `merge_queue` rule. GitHub refused that rule for this personal repo in experiment E12.
