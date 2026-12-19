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
3. From the repository on Razer, run the launcher with the upgraded executable.

   ```sh
   scripts/monitter-share omar --desktop /path/to/monitter-gpui-desktop
   ```

   If the upgraded client is already installed as `monitter`, use
   `scripts/monitter-share omar`. Look for **↗ omar** in the workspace bar
   before editing. Close that window to end the link. Launching Monitter
   normally still opens Razer's own agents.

## What changes on each computer

- Omar owns the agent list, project state, chat history, terminals, execution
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

The launcher reconnects a dropped SSH tunnel while its desktop is open.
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
cargo test --manifest-path desktop-gpui/Cargo.toml --locked -p monitter --lib -- --include-ignored experimental_desktop::ipc::unix::tests:: experimental_desktop::workspace_ --test-threads=1
npm run check:gpui
```

The Linux SSH check uses temporary keys and an isolated stdio server with
no listening network port. The Rust tests use separate temporary backend
profiles and exercise both directions of the link without starting a model.
