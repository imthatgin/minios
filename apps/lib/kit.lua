kit = {}

local function width_of(text, size, style)
  return ui.text_width(text, size, style or "regular")
end

local function height_of(size)
  return ui.text_height(size)
end

local function split_words(text)
  local words = {}
  local cur = ""
  for i = 1, #text do
    local ch = string.sub(text, i, i)
    if ch == " " then
      if #cur > 0 then
        words[#words + 1] = cur
        cur = ""
      end
    else
      cur = cur .. ch
    end
  end
  if #cur > 0 then
    words[#words + 1] = cur
  end
  return words
end

local function wrap(text, max_w, size, style)
  local lines = {}
  local line = ""
  local words = split_words(text)
  for i = 1, #words do
    local word = words[i]
    local candidate = word
    if #line > 0 then
      candidate = line .. " " .. word
    end
    if width_of(candidate, size, style) > max_w and #line > 0 then
      lines[#lines + 1] = line
      line = word
    else
      line = candidate
    end
  end
  if #line > 0 then
    lines[#lines + 1] = line
  end
  return lines
end

local function remember(w, x, y, width, height)
  w._x = x
  w._y = y
  w._w = width
  w._h = height
end

local function in_rect(w, x, y)
  return x >= w._x and x <= w._x + w._w and y >= w._y and y <= w._y + w._h
end

function kit.label(t)
  local w = {}
  local size = t.size or 16
  local style = t.style or "regular"
  local color = t.color or "black"
  local align = t.align or "left"
  local gap = t.gap or math.floor(size * 0.38)
  if t.w then w.w = t.w end
  function w:measure(width)
    w._lines = wrap(t.text or "", width, size, style)
    if #w._lines == 0 then
      w._h = 0
      return 0
    end
    w._h = #w._lines * height_of(size) + (#w._lines - 1) * gap
    return w._h
  end
  function w:draw(c, x, y, width)
    remember(w, x, y, width, w._h)
    for i = 1, #w._lines do
      local line = w._lines[i]
      local ty = y + (i - 1) * (height_of(size) + gap)
      local tx = x
      if align == "center" then
        tx = x + (width - width_of(line, size, style)) / 2
      elseif align == "right" then
        tx = x + width - width_of(line, size, style)
      end
      c:text(math.floor(tx), math.floor(ty), line, color, size, style)
    end
  end
  function w:hit(x, y)
    return nil
  end
  return w
end

function kit.button(t)
  local w = {}
  local size = t.size or 18
  local style = t.style or "regular"
  local color = t.color or "black"
  local pad = t.pad or math.floor(size * 0.45)
  local h = t.h or (height_of(size) + pad * 2)
  if t.w then w.w = t.w end
  function w:measure(width)
    w._h = h
    return h
  end
  function w:draw(c, x, y, width)
    remember(w, x, y, width, h)
    c:rect_stroke(x, y, width, h, color)
    local text = t.text or ""
    local tx = x + (width - width_of(text, size, style)) / 2
    local ty = y + (h - height_of(size)) / 2
    c:text(math.floor(tx), math.floor(ty), text, color, size, style)
  end
  function w:hit(x, y)
    if t.id and in_rect(w, x, y) then
      return t.id
    end
    return nil
  end
  return w
end

function kit.bar(t)
  local w = {}
  local h = t.h or 8
  local color = t.color or "black"
  function w:measure(width)
    w._h = h
    return h
  end
  function w:draw(c, x, y, width)
    remember(w, x, y, width, h)
    c:rect_stroke(x, y, width, h, color)
    local v = t.value or 0
    if v < 0 then v = 0 end
    if v > 1 then v = 1 end
    c:rect_fill(x + 2, y + 2, math.max(0, math.floor((width - 4) * v)), h - 4, color)
  end
  function w:hit(x, y)
    return nil
  end
  return w
end

function kit.rule(t)
  local w = {}
  local color = t.color or "gray"
  function w:measure(width)
    w._h = 2
    return 2
  end
  function w:draw(c, x, y, width)
    remember(w, x, y, width, 2)
    c:line(x, y, x + width - 1, y, color)
  end
  function w:hit(x, y)
    return nil
  end
  return w
end

function kit.spacer(t)
  local w = {}
  local h = (t and t.h) or 8
  function w:measure(width)
    w._h = h
    return h
  end
  function w:draw(c, x, y, width)
    remember(w, x, y, width, h)
  end
  function w:hit(x, y)
    return nil
  end
  return w
end

function kit.row(t)
  local w = {}
  local children = t.children or {}
  local gap = t.gap or 12
  local fixed_h = t.h
  function w:measure(width)
    local n = #children
    if n == 0 then
      w._h = 0
      return 0
    end
    local fixed = 0
    local flex = 0
    for i = 1, n do
      if children[i].w then
        fixed = fixed + children[i].w
      else
        flex = flex + 1
      end
    end
    local each = 0
    if flex > 0 then
      each = (width - gap * (n - 1) - fixed) / flex
    end
    local x = 0
    local max_h = 0
    for i = 1, n do
      local cw = children[i].w or each
      local ch = children[i]:measure(cw)
      if ch > max_h then
        max_h = ch
      end
      children[i]._slot_x = x
      children[i]._slot_w = cw
      x = x + cw + gap
    end
    w._h = fixed_h or max_h
    return w._h
  end
  function w:draw(c, x, y, width)
    remember(w, x, y, width, w._h)
    for i = 1, #children do
      children[i]:draw(c, x + children[i]._slot_x, y, children[i]._slot_w)
    end
  end
  function w:hit(x, y)
    for i = 1, #children do
      local hit = children[i]:hit(x, y)
      if hit then
        return hit
      end
    end
    return nil
  end
  return w
end

function kit.column(t)
  local w = {}
  local children = t.children or {}
  local gap = t.gap or 0
  local pad = t.pad or 0
  function w:measure(width)
    local inner = width - pad * 2
    local y = 0
    for i = 1, #children do
      local ch = children[i]:measure(inner)
      children[i]._slot_y = y
      y = y + ch + gap
    end
    w._h = y - gap + pad * 2
    if w._h < 0 then
      w._h = 0
    end
    return w._h
  end
  function w:draw(c, x, y, width)
    remember(w, x, y, width, w._h)
    for i = 1, #children do
      children[i]:draw(c, x + pad, y + pad + children[i]._slot_y, width - pad * 2)
    end
  end
  function w:hit(x, y)
    for i = 1, #children do
      local hit = children[i]:hit(x, y)
      if hit then
        return hit
      end
    end
    return nil
  end
  return w
end

function kit.list(t)
  local w = {}
  local items = t.items or {}
  local size = t.size or 18
  local sub_size = t.sub_size or math.floor(size * 0.72)
  local row_h = t.row_h or (height_of(size) + height_of(sub_size) + 24)
  local gap = t.gap or 0
  function w:measure(width)
    if #items == 0 then
      w._h = 0
      return 0
    end
    w._h = #items * row_h + (#items - 1) * gap
    return w._h
  end
  function w:draw(c, x, y, width)
    remember(w, x, y, width, w._h)
    local cy = y
    for i = 1, #items do
      local item = items[i]
      local color = item.color or "black"
      if item.enabled == false then
        color = "gray"
      end
      c:text(x + 4, cy + 10, item.text or "", color, size, item.style)
      if item.sub and item.sub ~= "" then
        c:text(x + 4, cy + 10 + height_of(size), item.sub, "gray", sub_size, "regular")
      end
      if i < #items then
        c:line(x, cy + row_h, x + width - 1, cy + row_h, "gray")
      end
      item._x = x
      item._y = cy
      item._w = width
      item._hh = row_h
      cy = cy + row_h + gap
    end
  end
  function w:hit(x, y)
    for i = 1, #items do
      local item = items[i]
      if item.id and item.enabled ~= false then
        if x >= item._x and x <= item._x + item._w
          and y >= item._y and y <= item._y + item._hh then
          return item.id
        end
      end
    end
    return nil
  end
  return w
end
