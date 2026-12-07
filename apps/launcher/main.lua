local page = 0
local wake_line = ""

function on.touch(x, y, phase)
  if phase == "down" then
    page = 1 - page
    ui.invalidate("partial")
  end
end

function on.button(name, down)
  if not down then
    return
  end
  if name == "ai" then
    page = 1
    ui.invalidate("gray")
  else
    page = 1 - page
    ui.invalidate("partial")
  end
end

function on.wake(reason)
  wake_line = "woke: " .. reason
  page = 0
  ui.invalidate("full")
end

function on.render(c)
  c:clear("white")
  c:rect_fill(0, 0, 800, 8, "black")
  c:text(24, 24, "Minios", "black", 5)
  c:text(24, 72, "lua launcher", "gray", 2)
  c:text(700, 24, sys.battery_percent() .. "%", "black", 2)
  c:line(24, 140, 776, 140, "black")

  if page == 0 then
    c:text(24, 170, "battery   " .. sys.battery_percent() .. "%", "black", 2)
    c:text(24, 210, "uptime    " .. sys.uptime_s() .. "s", "black", 2)
    c:text(24, 250, "sleep in  " .. sys.sleep_in_s() .. "s", "black", 2)
    c:text(24, 290, "refreshes " .. sys.refreshes(), "black", 2)
    c:text(24, 350, "tap or up / down switches page", "gray", 1)
    c:text(24, 370, "ai requests a grayscale repaint", "gray", 1)
    c:text(24, 390, "this card is a lua app on the rust kernel", "gray", 1)
  else
    c:text(24, 170, "Refresh log", "black", 3)
    c:text(24, 240, "total        " .. sys.refreshes(), "black", 2)
    c:text(24, 280, "since full   " .. sys.partials_since_full(), "black", 2)
    c:text(24, 320, "last mode    " .. sys.last_mode(), "black", 2)
    c:text(24, 360, "last took    " .. sys.last_refresh_ms() .. "ms", "black", 2)
  end

  c:line(24, 424, 776, 424, "gray")
  c:text(24, 440, wake_line, "gray", 2)
end
