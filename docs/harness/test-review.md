# Test review rules

Test behaviour, not implementation. A test is a change detector when it fails after a
correct refactor and passes after a real defect. Reject change detectors in review.

## Reject a test that

1. Asserts on a private function, a private field or the order of internal calls.
2. Mocks the unit under test, or mocks a pure function the unit calls.
3. Copies the implementation into the expected value, so that both sides compute the same thing.
4. Snapshots a whole output when the behaviour lives in two or three fields.
5. Weakens a fixture or a golden file in the same change as the code it judges. A person approves such a change with the verifier label.
6. Passes when you delete the body of the function it claims to cover.

## Accept a test that

1. Calls the public entry point with real inputs.
2. Asserts on the output, the exit code or a visible side effect.
3. Names the behaviour in its title, for example `rejects a skin with a repeated name`.
4. Uses a fake only at a process edge: the clock, the network or a child process.
5. Still passes after a refactor that keeps the behaviour.

## Quick check for a reviewer

- Break the code on purpose. Does a test fail? If not, the test checks nothing.
- Refactor the code without a behaviour change. Does a test fail? If so, the test checks the implementation.
