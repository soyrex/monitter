-- Run from the repository root: lua desktop-gpui/omarchy/shortcuts_test.lua
local bindings, dispatched, timers = {}, {}, {}
local active = { class = "com.monitter.gpui.experimental", address = "fixture" }
hl = {
  bind = function(chord, action, options) bindings[chord] = { action = action, options = options }; return {} end,
  get_active_window = function() return active end,
  dispatch = function(action) table.insert(dispatched, action) end,
  timer = function(callback) table.insert(timers, callback) end,
  dsp = { send_key_state = function(args) return args end },
}
local module = dofile("desktop-gpui/omarchy/monitter-shortcuts.lua")
local options = { repeat_ = true, description = "Original compositor action" }
local original = { focus = "up" }
-- All mapped command categories win inside Monitter, not just pane arrows.
for _, chord in ipairs({ "SUPER + UP", "SUPER + LEFT", "SUPER + RIGHT", "SUPER + DOWN",
  "SUPER + D", "SUPER + W", "SUPER + T", "SUPER + SHIFT + T", "SUPER + code:10",
  "SUPER + SHIFT + LEFT", "SUPER + ALT + UP", "SUPER + CTRL + RIGHT" }) do
  hl.bind(chord, original, options)
  assert(bindings[chord].options == options)
  bindings[chord].action()
  assert(dispatched[#dispatched].state == "down" and dispatched[#dispatched].window == active,
    chord .. " must reach Monitter when focused")
end
local monitter = active
active = { class = "foot" }
timers[1]()
assert(dispatched[#dispatched].state == "up" and dispatched[#dispatched].window == monitter,
  "Release must reach the original target if focus changes")
bindings["SUPER + UP"].action()
assert(dispatched[#dispatched] == original, "Other apps keep original compositor dispatchers")
local event
hl.bind("SUPER + D", function(value) event = value end, options)
bindings["SUPER + D"].action("original event")
assert(event == "original event", "Original callback arguments must survive")
active = monitter
local function core() error("Test invokes unwrapped core callbacks by identity only") end
for _, chord in ipairs({ "SUPER + RETURN", "SUPER + L", "SUPER + R", "SUPER + Q", "SUPER + Z",
  "SUPER + ALT + LEFT", "SUPER + ALT + RIGHT", "SUPER + K" }) do
  hl.bind(chord, core, options)
  assert(bindings[chord].action == core, chord .. " must remain compositor-owned")
end
module.install_missing()
assert(bindings["SUPER + K"].action == core)
assert(bindings["SUPER + ALT + LEFT"].action == core and bindings["SUPER + ALT + RIGHT"].action == core)
assert(bindings["SUPER + RETURN"].action == core and bindings["SUPER + L"].action == core)
assert(not bindings["SUPER + 1"], "Physical-key aliases must not create a duplicate route")
assert(bindings["SUPER + SHIFT + D"])
bindings["SUPER + SHIFT + D"].action()
assert(dispatched[#dispatched].key == "D" and dispatched[#dispatched].mods == "SUPER SHIFT")
active = { class = "foot" }
bindings["SUPER + SHIFT + D"].action()
assert(dispatched[#dispatched].window == active, "Unassigned chords still reach other apps")
active = nil
local before = #dispatched
bindings["SUPER + SHIFT + D"].action()
assert(#dispatched == before)
-- Reloads must neither recurse nor restore broad interception.
module = dofile("desktop-gpui/omarchy/monitter-shortcuts.lua")
hl.bind("SUPER + RETURN", core, options)
hl.bind("SUPER + L", core, options)
hl.bind("SUPER + K", core, options)
hl.bind("SUPER + ALT + LEFT", core, options)
hl.bind("SUPER + ALT + RIGHT", core, options)
hl.bind("SUPER + UP", original, options)
module.install_missing()
assert(bindings["SUPER + K"].action == core)
assert(bindings["SUPER + ALT + LEFT"].action == core and bindings["SUPER + ALT + RIGHT"].action == core)
assert(bindings["SUPER + RETURN"].action == core and bindings["SUPER + L"].action == core)
active = monitter
bindings["SUPER + UP"].action()
assert(dispatched[#dispatched].key == "UP")
print("Omarchy shortcut routing tests passed")
