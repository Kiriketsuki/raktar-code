# Test sizes

Each size is a budget, not a folder. The manifest key `harness.testSizes` sets one
command and one bound per size.

| Size | Bound | Where it runs | Command |
|:--|:--|:--|:--|
| Small | No network, no disk outside a temp folder. The whole set ends within `budgetSeconds`, 10 s at most | The pre-push hook | `ktemplate test small` |
| Medium | Localhost only | The `medium` job in CI | `ktemplate test medium` |
| Large | The full system | A kifune sandbox, never a GitHub runner | `ktemplate test large` |

## The Small budget

The runner stops the Small command when the budget ends, and the run fails. The cap is
10 s. The `budgetSeconds` field and the `HARNESS_SMALL_BUDGET_MS` variable can lower the
cap. Neither can raise it.

If a Small test needs more time, it is not a Small test. Move it to Medium.

## Test impact analysis

With `medium.select` set to `tia`, the runner writes the changed paths to a file. The
`KTEMPLATE_CHANGED_FILE` variable names the file. The Medium command reads the file and
picks the tests that the change can affect.

## Size tags

A test file in kTemplate names its size on its first line, for example `// @size small`.
kTemplate keeps Small tests in `test/small/` and Medium tests in `test/medium/`.
