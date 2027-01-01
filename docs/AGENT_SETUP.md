# Set up coding agents for Saanru

Use one project instruction file for Codex, Claude Code, and other coding tools. It gives agents the commands to read the language guide, inspect compiler proofs, test changes, and check native integration.

## Start or open a project

Install the compiler and make it available in the shell the agent uses. Create a project and check that it runs.

```sh
saanru version
saanru new my-app
cd my-app
saanru run
saanru guide
```

For an existing project, open its root and run `saanru install` if dependencies need restoring. Check the compiler version in the same environment the agent will use. [Install Saanru](INSTALL.md) · [Packages](PACKAGES.md)

## Add the project instructions

Save the [AGENTS.md starter](templates/saanru/AGENTS.md) at your project root. Merge it into any existing `AGENTS.md` and add the commands your project uses for tests, proof gates, and benchmarks. Keep it in version control with the project.

| Tool | Project instructions | Optional Saanru skill |
| --- | --- | --- |
| Codex | Reads root `AGENTS.md`. | Copy the full `skills/saanru/` directory to `.agents/skills/saanru/` and invoke `$saanru` in Codex. |
| Claude Code | Add the [`@AGENTS.md` import](templates/saanru/CLAUDE.md) to `CLAUDE.md` for compatibility across versions. Recent Claude Code versions can read `AGENTS.md` directly. | Copy the full directory to `.claude/skills/saanru/` and invoke `/saanru` in Claude Code. |
| Other coding tools | Point the tool's project instructions or first prompt to `AGENTS.md`. | If the tool supports Agent Skills, install the same folder at its documented project skill location. |

Start a project session from the directory containing `saanru.toml`. [Codex project instructions](https://developers.openai.com/codex/guides/agents-md) · [Codex skills](https://developers.openai.com/codex/skills) · [Claude Code project instructions](https://code.claude.com/docs/en/memory) · [Claude Code skills](https://code.claude.com/docs/en/skills)

From your project's root, clone the Saanru repository into a temporary directory and copy the project instructions.

```sh
saanru_source=$(mktemp -d)
git clone --depth 1 --filter=blob:none --sparse https://github.com/asikmydeen/saanru.git "$saanru_source"
git -C "$saanru_source" sparse-checkout set docs/templates/saanru skills/saanru
cp -i "$saanru_source/docs/templates/saanru/AGENTS.md" .
```

Then copy the optional skill for the tools you use. The folder includes the workflow, contract, and diagnostic references the skill reads. Merge updates into any locally customized skill.

```sh
# Codex
mkdir -p .agents/skills
cp -Ri "$saanru_source/skills/saanru" .agents/skills/

# Claude Code
cp -i "$saanru_source/docs/templates/saanru/CLAUDE.md" .
mkdir -p .claude/skills
cp -Ri "$saanru_source/skills/saanru" .claude/skills/
```

If you already have `CLAUDE.md`, keep its project guidance and add `@AGENTS.md` where needed. [Saanru skill source](../skills/saanru/)

## Give the agent a verifiable task

> Read AGENTS.md and run saanru guide. Preserve the existing public contracts, add a test for the changed behavior, and report which obligations were proved and which still run as checks. If you optimize a hot path or touch a foreign call, verify that path in a native build.

Try the [guarded edit walkthrough](https://asikmydeen.com/saanru/#agents) with its [downloadable Saanru example](../website/examples/agent-sample.snru).

```sh
saanru check --json
saanru contracts --json
saanru test
saanru build -o my-app
```

- **Check the facts.** `saanru contracts` labels which clauses are proved and which remain run-time checks. A function may assume its own `requires` clause. The report lists whether individual calls discharge that obligation. Use `saanru proofs -o evidence.json` to record proof evidence and `saanru proofs --verify evidence.json` to replay it against the same source. Use `saanru audit` to see remaining traps and effects. Put `saanru check --require-proved` in CI for entry points where all contract obligations must be proved. Loop invariants and `where` refinements must already be proved for compilation. [Contracts](guide/contracts.md) · [Proof coverage](TRUST.md)
- **Review edits against project laws.** `saanru agent symbol FILE NAME` returns the function's revision, signature, contracts, and analysis as JSON Lines. `saanru agent edit` previews a body-only change by default and applies it only with `--apply`. Pass the same revision and policy options to both steps. Projects with laws can name them on the edit and rerun the law gate in CI. Keep tests for behavior outside the contracts and laws. [Guarded edits and API diffs](AGENT_EDITS.md) · [Project laws](LAWS.md)
- **Measure native builds.** The default build uses C compiler optimization level 2 and keeps checks the compiler still needs. Establish a baseline with `saanru build -o baseline`. Measure the executable on fixed input and compare its output before timing a candidate. For a suitable workload, try `--parallel` for provably independent loops or recursive calls, or `--memoize` for pure self-recursive functions with integer arguments. Record the compiler flags, host, input, and median, with build time measured separately from run time. [Commands and build options](CLI.md)
- **Verify the interop boundary.** Use the existing Python, Node.js, Rust, or C dependency and record it in the project's package or link configuration. Keep pure logic easy to test in Saanru and test foreign calls, conversions, and error paths natively. Exported libraries also need a test in their calling host. The compiler records foreign effects, while the host tests check the behavior of foreign code. [Interop](INTEROP.md) · [C bindings](FFI.md)
