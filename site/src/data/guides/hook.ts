import type { CommandGuide } from "../commands";

const guide: CommandGuide = {
  group: "Agents",
  lead: "`rasp hook` is the command a coding agent runs as a hook. It reads the agent's JSON payload on stdin, checks what the agent just changed, and answers in the format that agent reads, so the agent sees rasp's findings and fixes them in the same turn. You rarely run it yourself: [`rasp init --agents`](/docs/commands/init/) writes the hook config that calls it.",
  sections: [
    {
      title: "How it works",
      blocks: [
        "The command takes two arguments: the agent and the event.",
        {
          code: "rasp hook <claude|codex|cursor|gemini|windsurf|cline|copilot> <post-tool|stop|session-start>",
        },
        "rasp reads the whole of stdin as JSON. It finds the project from the `cwd` field, or the first entry of `workspace_roots` or `workspaceRoots`, and falls back to the current directory. Then it loads the nearest `rasp.toml`, as `rasp check` does, and runs the event.",
        { h3: "post-tool" },
        "Runs after the agent edits files. rasp collects every edited path from the payload: `file_path`, `filePath`, `path`, `absolute_path` or `file`, at the top level or under `tool_input`, `tool_info`, `toolArgs`, `parameters` or `postToolUse`, including `toolArgs` sent as a JSON string. For Codex `apply_patch` calls it reads the paths from the `*** Add File:`, `*** Update File:` and `*** Move to:` lines of the patch.",
        "Each edited file is checked with the rules from its nearest `rasp.toml`. Safe fixes are applied in place unless `[agents] autofix = false`. Only errors are sent back. Warnings are left for you, so the agent is not interrupted by style nits.",
        { h3: "stop" },
        "Runs when the agent is about to finish. rasp checks every file changed since `HEAD` plus untracked files, without fixing anything, and if there are errors it asks the agent to fix them before it stops. If the payload says a stop hook is already active (`stop_hook_active`, `stopHookActive`, or a `loop_count` above zero), rasp stays silent, so an agent never loops on the same findings. Outside a git repository the stop hook does nothing.",
        { h3: "session-start" },
        "Runs when a session begins. rasp prints a short project summary: file count, languages, package managers, monorepo markers, the active rasp settings and the top-level directories. The agent starts the session knowing the project and that rasp is watching.",
        { h3: "The report" },
        'Findings are listed one per line as `path:line:column rule message`. The list holds at most ten findings and stays under 2,000 bytes, with `+N more` at the end when it is cut. When there is nothing to report, rasp prints nothing and exits `0`. The one exception is Cline, which always gets `{"cancel":false}`.',
      ],
    },
    {
      title: "How each agent receives findings",
      blocks: [
        "The same findings are wrapped differently for each agent, because each agent reads hook output its own way.",
        {
          table: {
            head: ["Agent", "post-tool", "stop", "session-start"],
            rows: [
              [
                "`claude`",
                "Exit code `2` with the findings on stderr",
                '`{"decision":"block","reason":...}`',
                "Plain text on stdout",
              ],
              [
                "`codex`",
                "`decision: block` plus `hookSpecificOutput.additionalContext`",
                '`{"decision":"block","reason":...}`',
                "`hookSpecificOutput.additionalContext`",
              ],
              [
                "`cursor`",
                '`{"additional_context":...}`',
                '`{"followup_message":...}`',
                '`{"additional_context":...}`',
              ],
              [
                "`gemini`",
                "`hookSpecificOutput.additionalContext` for `AfterTool`",
                '`{"decision":"deny","reason":...}`',
                "`hookSpecificOutput.additionalContext`",
              ],
              [
                "`windsurf`",
                "Plain text on stdout",
                "Plain text on stdout",
                "Plain text on stdout",
              ],
              [
                "`cline`",
                '`{"cancel":false,"contextModification":...,"errorMessage":""}`',
                "The same",
                "The same",
              ],
              [
                "`copilot`",
                '`{"additionalContext":...}`',
                '`{"decision":"block","reason":...}`',
                '`{"additionalContext":...}`',
              ],
            ],
          },
        },
        "Zed is not in this list because Zed has no hooks. It uses [`rasp mcp`](/docs/commands/mcp/) instead.",
      ],
    },
    {
      title: "When to use it",
      blocks: [
        "Let `rasp init --agents` write the hook config, then forget about it. Run `rasp hook` by hand only to see what an agent would receive, or to wire an agent setup that `rasp init` does not write, such as a user level hook file.",
        "For agents without hooks, or to let the agent decide when to check, use [`rasp mcp`](/docs/commands/mcp/). Hooks and MCP work well together.",
      ],
    },
    {
      title: "Options",
      blocks: [
        {
          options: [
            {
              flag: "<AGENT>",
              text: "The agent that runs the hook: `claude`, `codex`, `cursor`, `gemini`, `windsurf`, `cline` or `copilot`. It decides the reply format.",
            },
            {
              flag: "<EVENT>",
              text: "`post-tool` after an edit, `stop` before the agent finishes, or `session-start` when a session begins.",
            },
          ],
        },
      ],
    },
    {
      title: "Configuration",
      blocks: [
        "One key in `rasp.toml` changes how hooks behave:",
        { code: "[agents]\nautofix = false" },
        {
          defs: [
            [
              "`autofix`",
              "Apply safe fixes to edited files in the `post-tool` hook. Default `true`. Set it to `false` and rasp leaves files as the agent wrote them. Fixable problems that are warnings are then not reported either, since hooks only report errors.",
            ],
          ],
        },
        "Rule levels, presets, overrides and excludes come from the same `rasp.toml` that `rasp check` reads, so turning a rule up to `error` makes the hooks report it. See [Configuration](/docs/configuration/).",
      ],
    },
    {
      title: "Output and exit codes",
      blocks: [
        "Here an agent broke a JSON file. Claude Code's post-tool hook gets this on stderr, with exit code `2`:",
        {
          code: "config.json:1:18 json-syntax invalid JSON: key must be a string at line 1 column 18",
        },
        "The stop hook for Claude Code, Codex and Copilot prints one JSON line:",
        {
          code: '{"decision":"block","reason":"rasp found 1 error(s) in changed files. Fix them before finishing (run `rasp explain <rule>` for details):\\nconfig.json:1:18 json-syntax invalid JSON: key must be a string at line 1 column 18\\n"}',
        },
        "The session-start summary in a small TypeScript project with no `rasp.toml`:",
        {
          code: "rasp project context\nfiles: 2\nlanguages: typescript 1, json 1\npackage managers: none\nmonorepo markers: none\nconfig: defaults (no rasp.toml) preset=recommended rules=0 overrides=0 custom=none excludes=none autofix=true\ntop-level dirs: src\nrasp checks edited files after each write and changed files before stopping; run `rasp explain <rule>` for any finding.",
        },
        "The exit code is `0` in every case except the Claude Code post-tool hook with findings, which exits `2` because that is how Claude Code feeds stderr back to the model. Invalid JSON on stdin, or a `rasp.toml` that does not load, exits `2` with an error on stderr. Empty stdin is treated as an empty payload.",
      ],
    },
    {
      title: "Recipes",
      blocks: [
        {
          recipes: [
            {
              command:
                'echo \'{"cwd":".","tool_input":{"file_path":"src/app.ts"}}\' | rasp hook claude post-tool',
              text: "See what Claude Code would get after editing `src/app.ts`.",
            },
            {
              command: 'echo \'{"cwd":"."}\' | rasp hook cursor stop',
              text: "Preview the follow-up message Cursor would get before it stops.",
            },
            {
              command: "echo '{}' | rasp hook codex session-start",
              text: "Print the session summary Codex receives, for the current directory.",
            },
            {
              command: "rasp hook claude post-tool < payload.json; echo $?",
              text: "Replay a saved payload and check the exit code.",
            },
          ],
        },
      ],
    },
    {
      title: "Limits and troubleshooting",
      blocks: [
        {
          list: [
            "If the agent never reacts, run the hook by hand with a sample payload. No output and exit `0` means there were no errors in that file.",
            "Edited paths that do not exist, or are not files, are skipped. Relative paths are resolved against the payload's `cwd`.",
            "Warnings are never sent to the agent. Raise a rule to `error` in `rasp.toml` if you want the agent to fix it.",
            "The stop hook asks once. If the agent stops again with errors left, rasp lets it finish.",
            "`rasp` must be on the `PATH` the agent uses to run hooks.",
          ],
        },
      ],
    },
  ],
  related: [
    { href: "/docs/agents/", label: "Coding agents" },
    { href: "/docs/commands/init/", label: "rasp init" },
    { href: "/docs/commands/mcp/", label: "rasp mcp" },
    { href: "/docs/commands/check/", label: "rasp check" },
  ],
};

export default guide;
