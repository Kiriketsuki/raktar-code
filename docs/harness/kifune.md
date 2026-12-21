# Large tests on kifune

kifune runs a heavy job on a throwaway sandbox. The `harness.adapters.kifune` adapter
must be on before `harness.testSizes.large` can be on (rule V5).

## Steps

1. Push the branch. The sandbox clones it from the remote.
2. Start a sandbox for the repo with the kifune tool.
3. On the sandbox, run `KIFUNE_SANDBOX=1 ktemplate test large`.
4. Read the exit code and the test report.
5. Stop the sandbox when the run ends.

`ktemplate test large` refuses to run on a GitHub runner, and it refuses to run on a
machine without `KIFUNE_SANDBOX=1`. A sandbox serves only the owners that the kifune
setup allows.
