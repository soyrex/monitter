# Activity dashboard on Linux

The Network button and Network Diagram command open the native map of agent tasks and their connections. The map does not require the browser or LAN access.

The Activity tab and Activity Dashboard command open the owner dashboard inside a window-local browser. Watch switches to the native grid of active agents. Pop out opens the same URL in a separate browser window. Each browser profile signs in independently. Neither action enables network access.

The installed profile needs the owner web build published under lan-web and the authenticated listener running on port 19436. If stopped, open Settings → LAN access on a trusted network, then choose Reload. This service also exposes the full owner login to reachable devices. Use the trusted HTTPS address with ?dashboard=1 for the phone.

The native client writes desktop-appearance.json next to the web entry point when its appearance changes. Like the login screen, this file is readable before login. Its contents are limited to the resolved palette, dark mode, interface scale and motion flag. The LAN client checks every five seconds while visible. Authenticated workspace preferences such as typography and density come from the normal snapshot. Browser sessions, authentication, permissions, native window effects and OS integrations stay local. The narrow dashboard uses its own responsive sizing.

The dashboard uses the existing SparkleField with the selected working animation. Waiting, offline and inactive cards stay still. On wide screens rows share remaining height above the totals note. Run scripts/agent-dashboard-test.mjs with Node after the production web build to verify the client.

Select Review or a waiting card to respond in a dialog. Close or press Escape to leave the request pending. Other agent cards and milestones open the owning chat.
