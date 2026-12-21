## PR Naming Convention

Use a Conventional Commits title: `<type>[(scope)]: <Description>`. The `ci`
check rejects any other form. It has no `epic` or `saga` type.

| Issue type | PR Title Format |
|------------|-----------------|
| Epic | `feat: Name of Epic` |
| Feature | `feat: Name of Feature` |
| Task | `chore: Name of Task` |
| Bug | `fix: Name of Bug` |
| Hotfix | `hotfix: Name of Hotfix` |

> Every PR merges with a squash merge. Give each commit on your branch a clear message, because the squash puts them into one commit on main.

---

## Summary

<!-- Describe what this PR does and why. One paragraph is fine. -->

Closes #<!-- issue number -->

---

## Changes

<!-- Brief bullet list of what changed. -->

-

---

## Testing

<!-- Describe how you tested this change. -->

### Pre-PR checklist

- [ ] Tests pass locally
- [ ] No regressions introduced
- [ ] Documentation updated if needed

---

## Notes for reviewers

<!-- Anything a reviewer should pay special attention to, or known limitations. -->
