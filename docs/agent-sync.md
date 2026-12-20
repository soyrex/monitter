# Use one Monitter workspace from two computers

Choose the computer that already has the agents, projects and chats you want to use.
For example, leave Omar's backend running and open a linked desktop on Razer.
Both computers keep their own backend. The linked window on Razer works directly
with Omar's agents. Adding or editing an agent in either view updates the same
record. Starting a task uses the host and working folder configured on Omar.

## Open the shared view

1. Use matching builds of the GPUI desktop and backend from this change on both
   computers. Start Monitter normally on each. On Omar, create or open the named
   workspaces you want to share.
2. On Razer, use a trusted SSH alias for your own account on Omar. Confirm
   that `ssh omar` already works with a verified host key and noninteractive
   authentication. Both computers need Python 3 and OpenSSH with Unix socket
   forwarding. The SSH login must resolve the same Monitter profile as Omar's
   running desktop, including any custom `MONITTER_GPUI_PROFILE_DIR`.
3. On Razer, close its local window and leave the backend running. To share
   Omar's view whenever you open the desktop, keep this running on Razer.

   ```sh
   scripts/monitter-share omar --serve --local-agents
   ```

   Wait for the confirmation, then open the desktop normally. Look for
   **↗ omar** in the workspace bar. Existing windows keep their original
   profile. You can close and reopen either GUI without ending this link.
   Ctrl-C in the launcher ends the link. Close shared windows before returning
   to your local profile. If the launcher was killed abruptly, run it again
   and exit cleanly to remove the private selection file.

For a single shared window, omit `--serve`. The launcher starts `monitter`
or the executable supplied with `--desktop /path/to/monitter-gpui-desktop`.
Closing this window ends that link. Omit `--local-agents` to leave all
provider connections under Omar's usual SSH configuration.

## Where agents run

Only enable `--local-agents` when you trust Omar with execution as your
Razer account, including access to its CLI credentials and files. This
applies to launches from **either** desktop and to scheduled work. The
SSH server must allow private Unix socket forwarding both ways and local
TCP forwarding for the loopback collaboration broker.

- Omar must have exactly one SSH host with Razer's hostname, login user and
  standard port 22. Check `hostname` and `id -un` on Razer. The display name,
  IP aliases and similar-looking hostnames never select the machine. An
  ambiguous or missing match stops registration.
- New resident Codex launches (default path or `codex`) and Hermes ACP
  (`hermes acp`) for that saved host start in the configured folder on Razer.
  Install the CLIs in Razer's PATH or `~/.local/bin`. Their stdio and
  collaboration traffic travel over the already-open Razer-to-Omar link.
  Omar does not need to SSH back into Razer to launch them.
- Other hosts, custom commands, other providers, terminals, Git and file
  operations keep their usual connections. An existing SSH session stays
  on its original connection. The link never takes over that process.
- Keep the launcher running during local turns. Losing the link stops
  processes started through it. After its registration ends, future launches
  use Omar's saved SSH route until Razer registers again.

## What changes on each computer

- Omar owns the agent list, project state, chat history, terminals, run state
  and schedules. A linked desktop has full owner access, including the ability
  to send messages, change configuration and run commands. Only use this with
  computers and accounts you trust with that access.
- Named workspaces, pane layouts, selection, order, tile theme and saved layouts
  use Omar's workspace database. Keep one workspace window per client for live
  layout refresh. The desktop checks for changes every two seconds and defers
  applying them during local edits. When a save conflicts, reload the saved
  layout and reapply the change.
- Razer keeps a separate local cache and drafts for the linked view. The
  launcher does not copy SSH keys, CLI homes or session databases. A selected
  attachment is read on Razer and uploaded to its destination on Omar.
- This is an online shared view. Existing independent profiles stay separate.
  It does not merge Razer's local agents into Omar or run a second copy of
  Omar's sessions. To view Razer's profile from Omar, reverse the connection.

## Connection problems

The launcher reconnects a dropped SSH tunnel while it is running.
If the owner backend restarts, reconnect the desktop for a fresh snapshot.
If a command's result is uncertain, check the chat before sending it again.
When the link is down, writes cannot switch to the local workspace.

If the host label is missing, close the window and check the client executable.
For connection errors check the backend versions, SSH host alias, profile path
and the server's Unix socket forwarding policy. No Monitter TCP listener or
mobile pairing is required.

## Focused checks

```sh
python3 scripts/test-monitter-share.py
cargo test --manifest-path desktop-gpui/Cargo.toml --locked -p monitter --lib -- --include-ignored runner::linked_host::tests:: experimental_desktop::ipc::unix::tests:: experimental_desktop::workspace_ --test-threads=1
npm run check:gpui
```

The Linux SSH check uses temporary keys and an isolated stdio server with
no listening network port. The Rust tests use separate temporary backend
profiles and exercise both directions of the link without starting a model.
