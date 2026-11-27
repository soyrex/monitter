-- Load before Omarchy defaults to preserve their callbacks and options.
-- Forward mapped Monitter commands while focused; leave other chords to Omarchy.
-- Call install_missing() after personal bindings are loaded.
local M = {}
local app_id = "com.monitter.gpui.experimental"
local routes, seen = {}, {}
local order = { "SUPER", "CTRL", "ALT", "SHIFT" }
local physical = { ["CODE:20"] = "MINUS", ["CODE:21"] = "EQUAL" }
for n = 1, 9 do physical["CODE:" .. (n + 9)] = tostring(n) end
physical["CODE:19"] = "0"
local names = { ["="] = "EQUAL", ["-"] = "MINUS", [","] = "COMMA", ["["] = "BRACKETLEFT", ["]"] = "BRACKETRIGHT", ENTER = "RETURN" }
local function normalize(chord)
  local mods, key = {}, nil
  for raw in chord:gmatch("[^+]+") do
    local token = raw:match("^%s*(.-)%s*$"):upper()
    if token == "SUPER" or token == "CTRL" or token == "ALT" or token == "SHIFT" then
      mods[token] = true
    else
      key = physical[token] or names[token] or token
    end
  end
  local result = {}
  for _, mod in ipairs(order) do if mods[mod] then table.insert(result, mod) end end
  table.insert(result, key or "")
  return table.concat(result, " + "), table.concat(result, " ", 1, #result - 1), key
end
local function add(modifiers, keys)
  for key in keys:gmatch("%S+") do
    local chord, mods, name = normalize(modifiers .. " + " .. key)
    routes[chord] = { mods = mods, key = name }
  end
end
-- Global mappings registered by native_navigation, shortcut_desktop and native_menu.
-- Command=Super, Option=Alt. Do not include context-only browser shortcuts.
-- Super+Return is explicitly reserved for Omarchy's terminal launcher.
-- Super+L has no global Monitter command; it must keep changing Omarchy layouts.
-- Super+K stays with Omarchy's keybindings menu.
add("SUPER", "T W D 0 1 2 3 4 5 6 7 8 9 COMMA BRACKETLEFT BRACKETRIGHT B P LEFT RIGHT UP DOWN EQUAL MINUS H M")
add("SUPER + SHIFT", "D C T B L LEFT RIGHT UP DOWN EQUAL")
-- Super+Alt+Left/Right belong to Hyprland workspace navigation.
add("SUPER + ALT", "UP DOWN EQUAL H")
add("SUPER + CTRL", "LEFT RIGHT UP DOWN F")

local function forward(route, window)
  hl.dispatch(hl.dsp.send_key_state({ mods = route.mods, key = route.key, state = "down", window = window }))
  hl.timer(function()
    hl.dispatch(hl.dsp.send_key_state({ mods = route.mods, key = route.key, state = "up", window = window }))
  end, { timeout = 50, type = "oneshot" })
end
local function handler(route, original)
  return function(...)
    local window = hl.get_active_window()
    if window and window.class == app_id then
      forward(route, window)
    elseif original then
      if type(original) == "function" then original(...) else hl.dispatch(original) end
    elseif window then
      -- Preserve ordinary delivery for chords which had no compositor binding.
      forward(route, window)
    end
  end
end
-- Hyprland may retain its Lua state on reload: never wrap our own wrapper.
_G.monitter_original_hypr_bind = _G.monitter_original_hypr_bind or hl.bind
local original_bind = _G.monitter_original_hypr_bind
hl.bind = function(chord, dispatcher, options)
  local key = normalize(chord)
  local route = routes[key]
  if route then
    seen[key] = true
    return original_bind(chord, handler(route, dispatcher), options)
  end
  return original_bind(chord, dispatcher, options)
end
function M.install_missing()
  for chord, route in pairs(routes) do
    if not seen[chord] then
      original_bind(chord, handler(route), { description = "Monitter Mac shortcut: " .. chord })
    end
  end
end
return M
