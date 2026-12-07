local current = "home"
local wake_line = ""
local sound_on = true
local saver_on = false
local page = nil

local order = { "home", "apps", "settings", "about" }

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

local function open(name)
  current = name
  ui.invalidate("partial")
end

local function build_home()
  local power = "on battery"
  if sys.battery_charging() then
    power = "charging"
  end
  return kit.column{
    pad = 32,
    gap = 16,
    children = {
      kit.row{
        h = 44,
        children = {
          kit.label{ text = "Minios", size = 34, style = "bold" },
          kit.label{ text = clock_text(), size = 20, color = "gray", align = "right", w = 120 },
        },
      },
      kit.rule{},
      kit.label{ text = clock_text(), size = 116, style = "bold", align = "center" },
      kit.label{
        text = "up " .. sys.uptime_s() .. "s  -  " .. power,
        size = 18,
        color = "gray",
        align = "center",
      },
      kit.row{
        gap = 10,
        children = {
          kit.label{ text = "battery", size = 18 },
          kit.label{ text = sys.battery_percent() .. "%", size = 18, align = "right", w = 80 },
        },
      },
      kit.bar{ value = sys.battery_percent() / 100, h = 10 },
      kit.row{
        gap = 10,
        children = {
          kit.button{ text = "Apps", id = "nav:apps", w = 224 },
          kit.button{ text = "Settings", id = "nav:settings", w = 224 },
          kit.button{ text = "About", id = "nav:about", w = 224 },
        },
      },
      kit.label{
        text = "up / down switch pages   ai repaints in grayscale",
        size = 13,
        color = "gray",
        align = "center",
      },
    },
  }
end

local function build_apps()
  return kit.column{
    pad = 32,
    gap = 16,
    children = {
      kit.label{ text = "Apps", size = 40, style = "bold" },
      kit.rule{},
      kit.list{
        size = 22,
        items = {
          { text = "Settings", sub = "sound and power", id = "nav:settings" },
          { text = "About", sub = "system info", id = "nav:about" },
          { text = "Weather", sub = "arrives with networking (M4)", enabled = false },
          { text = "Notes", sub = "arrives with the store (M5)", enabled = false },
        },
      },
      kit.spacer{},
      kit.button{ text = "Home", id = "nav:home" },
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
    pad = 32,
    gap = 16,
    children = {
      kit.label{ text = "Settings", size = 40, style = "bold" },
      kit.rule{},
      kit.list{ size = 22, items = items },
      kit.spacer{},
      kit.button{ text = "Home", id = "nav:home" },
    },
  }
end

local function build_about()
  return kit.column{
    pad = 32,
    gap = 12,
    children = {
      kit.label{ text = "About", size = 40, style = "bold" },
      kit.rule{},
      kit.label{ text = "Minios 0.1 on reTerminal Sticky", size = 20 },
      kit.label{ text = "rust kernel - lua apps - pure rust vm", size = 15, color = "gray" },
      kit.spacer{ h = 10 },
      kit.label{ text = "uptime      " .. sys.uptime_s() .. "s", size = 16 },
      kit.label{ text = "refreshes   " .. sys.refreshes(), size = 16 },
      kit.label{ text = "since full  " .. sys.partials_since_full(), size = 16 },
      kit.label{ text = "last mode   " .. sys.last_mode(), size = 16 },
      kit.label{ text = "last took   " .. sys.last_refresh_ms() .. "ms", size = 16 },
      kit.label{ text = wake_line, size = 13, color = "gray" },
      kit.spacer{},
      kit.button{ text = "Home", id = "nav:home" },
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
  page = builders[current]()
  page:measure(ui.width())
  page:draw(c, 0, 0, ui.width())
end

function on.touch(x, y, phase)
  if phase ~= "up" or not page then
    return
  end
  local hit = page:hit(x, y)
  if not hit then
    return
  end
  if string.sub(hit, 1, 4) == "nav:" then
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
  local i = 1
  while i <= #order and order[i] ~= current do
    i = i + 1
  end
  local step = 1
  if name == "up" then
    step = -1
  end
  open(order[((i - 1 + step) % #order) + 1])
end

function on.wake(reason)
  wake_line = "woke: " .. reason
  current = "home"
  ui.invalidate("full")
end
