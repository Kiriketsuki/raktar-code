globalThis.fleetData = {
  "ref": "5d30c84ae1000714a3206ec997d4413ef8ff7699",
  "waves": [
    "pilot A",
    "pilot B",
    "1",
    "2",
    "3",
    "last"
  ],
  "counts": [
    1,
    1,
    5,
    4,
    2,
    2
  ],
  "catalog": [
    {
      "key": "ci",
      "paths": [
        ".github/workflows/ci.yml"
      ]
    },
    {
      "key": "steLint",
      "paths": [
        ".github/workflows/ste-lint.yml"
      ]
    },
    {
      "key": "release",
      "paths": [
        ".github/workflows/release.yml",
        "cliff.toml"
      ]
    },
    {
      "key": "hierarchy",
      "paths": [
        "hierarchy.json"
      ]
    },
    {
      "key": "branching",
      "paths": [
        ".github/workflows/issue-branch-handler.yml",
        ".github/actions/sanitize-branch-name/action.yml"
      ]
    },
    {
      "key": "harness",
      "paths": [
        "AGENTS.md",
        "CLAUDE.md"
      ]
    }
  ],
  "presets": {
    "minimal": [
      true,
      false,
      true,
      false,
      true,
      false
    ],
    "standard": [
      true,
      false,
      true,
      true,
      true,
      false
    ],
    "agentic": [
      true,
      true,
      true,
      true,
      true,
      true
    ]
  }
};
