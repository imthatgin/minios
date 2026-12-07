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
  c:rect_fill(0, 0, 800, 6, "black")
  c:text(24, 24, "Minios", "black", 52, "bold")
  c:text(24, 92, "lua launcher", "gray", 16)
  c:text(688, 32, sys.battery_percent() .. "%", "black", 20)
  c:line(24, 128, 776, 128, "black")

  if page == 0 then
    c:text(24, 152, "battery   " .. sys.battery_percent() .. "%", "black", 18)
    c:text(24, 184, "uptime    " .. sys.uptime_s() .. "s", "black", 18)
    c:text(24, 216, "sleep in  " .. sys.sleep_in_s() .. "s", "black", 18)
    c:text(24, 248, "refreshes " .. sys.refreshes(), "black", 18)
    c:text(24, 300, "tap or up / down switches page", "gray", 13)
    c:text(24, 324, "ai requests a grayscale repaint", "gray", 13)
    c:text(24, 348, "this card is a lua app on the rust kernel", "gray", 13)
  else
    c:text(24, 156, "Refresh log", "black", 30, "bold")
    c:text(24, 216, "total        " .. sys.refreshes(), "black", 18)
    c:text(24, 248, "since full   " .. sys.partials_since_full(), "black", 18)
    c:text(24, 280, "last mode    " .. sys.last_mode(), "black", 18)
    c:text(24, 312, "last took    " .. sys.last_refresh_ms() .. "ms", "black", 18)
  end

  c:line(24, 428, 776, 428, "gray")
  c:text(24, 440, wake_line, "gray", 14)
end
