local current = "home"
local wake_line = ""
local sound_on = true
local saver_on = false
local page = nil
local swipe = kit.swipe_guard{ threshold = 110 }

local order = { "home", "apps", "settings", "about" }

local tab_items = {
  { text = "Home", id = "tab:home" },
  { text = "Apps", id = "tab:apps" },
  { text = "Settings", id = "tab:settings" },
  { text = "About", id = "tab:about" },
}

local function pad2(n)
  if n < 10 then
    return "0" .. n
  end
  return "" .. n
end

local function clock_text()
  local t = sys.clock_s()
  local h = math.floor(t / 3600) % 24
  local m = math.floor(t / 60) % 60
  return pad2(h) .. ":" .. pad2(m)
end

local function battery_text()
  local t = sys.battery_percent() .. "%"
  if sys.battery_charging() then
    t = t .. " +"
  end
  return t
end

local function open(name)
  current = name
  ui.invalidate("partial")
end

local function step_page(dir)
  local i = 1
  while i <= #order and order[i] ~= current do
    i = i + 1
  end
  current = order[((i - 1 + dir) % #order) + 1]
  ui.invalidate("partial")
end

local function chrome(content)
  return kit.column{
    pad = 0,
    gap = 0,
    children = {
      kit.row{
        h = 30,
        gap = 0,
        children = {
          kit.label{ text = "  " .. clock_text(), size = 16, color = "gray", w = 240 },
          kit.spacer{},
          kit.label{ text = battery_text() .. "  ", size = 16, color = "gray", align = "right", w = 200 },
        },
      },
      kit.tabs{ items = tab_items, active = "tab:" .. current, h = 44 },
      content,
    },
  }
end

local function build_home()
  return kit.column{
    pad = 24,
    gap = 14,
    children = {
      kit.label{ text = clock_text(), size = 104, style = "bold", align = "center" },
      kit.label{
        text = "up " .. sys.uptime_s() .. "s",
        size = 16,
        color = "gray",
        align = "center",
      },
      kit.spacer{ h = 6 },
      kit.bar{ value = sys.battery_percent() / 100, h = 10 },
      kit.row{
        children = {
          kit.label{ text = "battery", size = 16 },
          kit.label{ text = sys.battery_percent() .. "%", size = 16, align = "right", w = 80 },
        },
      },
      kit.row{
        gap = 10,
        children = {
          kit.button{ text = "Apps", id = "nav:apps", w = 224 },
          kit.button{ text = "Settings", id = "nav:settings", w = 224 },
          kit.button{ text = "About", id = "nav:about", w = 224 },
        },
      },
      kit.label{
        text = "swipe left / right to change page   ai repaints in grayscale",
        size = 13,
        color = "gray",
        align = "center",
      },
    },
  }
end

local function build_apps()
  return kit.column{
    pad = 24,
    gap = 16,
    children = {
      kit.label{ text = "Apps", size = 34, style = "bold" },
      kit.rule{},
      kit.list{
        size = 20,
        items = {
          { text = "Settings", sub = "sound and power", id = "nav:settings" },
          { text = "About", sub = "system info", id = "nav:about" },
          { text = "Weather", sub = "arrives with networking (M4)", enabled = false },
          { text = "Notes", sub = "arrives with the store (M5)", enabled = false },
        },
      },
    },
  }
end

local function build_settings()
  local items = {
    {
      text = "sound: " .. (sound_on and "on" or "off"),
      sub = "buzzer feedback on taps",
      id = "set:sound",
    },
    {
      text = "battery saver: " .. (saver_on and "on" or "off"),
      sub = "sleeps sooner when idle",
      id = "set:saver",
    },
    {
      text = "persist settings",
      sub = "arrives with the kv store (M2)",
      enabled = false,
    },
  }
  return kit.column{
    pad = 24,
    gap = 16,
    children = {
      kit.label{ text = "Settings", size = 34, style = "bold" },
      kit.rule{},
      kit.list{ size = 20, items = items },
    },
  }
end

local function build_about()
  return kit.column{
    pad = 24,
    gap = 12,
    children = {
      kit.label{ text = "Minios 0.1 on reTerminal Sticky", size = 20 },
      kit.label{ text = "rust kernel - lua apps - pure rust vm", size = 14, color = "gray" },
      kit.spacer{ h = 8 },
      kit.label{ text = "uptime      " .. sys.uptime_s() .. "s", size = 16 },
      kit.label{ text = "refreshes   " .. sys.refreshes(), size = 16 },
      kit.label{ text = "since full  " .. sys.partials_since_full(), size = 16 },
      kit.label{ text = "last mode   " .. sys.last_mode(), size = 16 },
      kit.label{ text = "last took   " .. sys.last_refresh_ms() .. "ms", size = 16 },
      kit.label{ text = wake_line, size = 13, color = "gray" },
    },
  }
end

local builders = {
  home = build_home,
  apps = build_apps,
  settings = build_settings,
  about = build_about,
}

function on.render(c)
  c:clear("white")
  page = chrome(builders[current]())
  page:measure(ui.width())
  page:draw(c, 0, 0, ui.width())
end

function on.touch(x, y, phase)
  if not page then
    return
  end
  local gesture = swipe:feed(phase, x, y)
  if gesture == "left" then
    step_page(1)
    return
  end
  if gesture == "right" then
    step_page(-1)
    return
  end
  if phase ~= "up" then
    return
  end
  local hit = page:hit(x, y)
  if not hit then
    return
  end
  if string.sub(hit, 1, 4) == "tab:" then
    open(string.sub(hit, 5))
  elseif string.sub(hit, 1, 4) == "nav:" then
    open(string.sub(hit, 5))
  elseif hit == "set:sound" then
    sound_on = not sound_on
    ui.invalidate("partial")
  elseif hit == "set:saver" then
    saver_on = not saver_on
    ui.invalidate("partial")
  end
end

function on.button(name, down)
  if not down then
    return
  end
  if name == "ai" then
    ui.invalidate("gray")
    return
  end
  if name == "up" then
    step_page(-1)
  else
    step_page(1)
  end
end

function on.wake(reason)
  wake_line = "woke: " .. reason
  current = "home"
  ui.invalidate("full")
end
