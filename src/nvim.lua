-- Written by PaperDesk: nvim in the desktop's colours. Only for the nvim inside PaperDesk.
local at = vim.env.PAPERDESK_COLORS
local ok, c = pcall(dofile, at)
if not ok then return end
vim.o.termguicolors = true
vim.o.background = c.paper and 'light' or 'dark'
vim.cmd('highlight clear')
vim.g.colors_name = 'paperdesk'
local function rgb(h) return tonumber(h:sub(2, 3), 16), tonumber(h:sub(4, 5), 16), tonumber(h:sub(6, 7), 16) end
local function mix(a, b, t)
  local r, g, d = rgb(a); local x, y, z = rgb(b)
  local f = function(p, q) return math.floor(p + (q - p) * t + 0.5) end
  return string.format('#%02x%02x%02x', f(r, x), f(g, y), f(d, z))
end
local a = c.ansi
local red, green, yellow, blue, violet, cyan = a[2], a[3], a[4], a[5], a[6], a[7]
-- the hue of the desktop leads, the rest stays near it
local main = c.text
local function near(x) return c.whole and x or mix(x, main, 0.35) end
local soft, line, pick, dim = mix(c.bg, c.fg, 0.05), mix(c.bg, c.fg, 0.09), mix(c.bg, main, 0.30), mix(c.fg, c.bg, 0.48)
local S = {
  Normal = { fg = c.fg, bg = c.bg }, NormalFloat = { fg = c.fg, bg = soft }, FloatBorder = { fg = main, bg = soft }, FloatTitle = { fg = c.top, bg = soft, bold = true },
  Comment = { fg = dim, italic = true }, LineNr = { fg = mix(c.fg, c.bg, 0.65) }, CursorLineNr = { fg = main, bold = true }, CursorLine = { bg = line }, CursorColumn = { bg = line }, ColorColumn = { bg = line },
  Visual = { bg = pick }, Search = { fg = c.ground, bg = main }, IncSearch = { fg = c.ground, bg = c.sel, bold = true }, CurSearch = { link = 'IncSearch' }, MatchParen = { fg = c.top, bg = pick, bold = true },
  StatusLine = { fg = c.fg, bg = pick }, StatusLineNC = { fg = dim, bg = line }, TabLine = { fg = dim, bg = line }, TabLineFill = { bg = line }, TabLineSel = { fg = c.top, bg = pick, bold = true }, WinBar = { fg = main }, WinBarNC = { fg = dim },
  WinSeparator = { fg = pick }, SignColumn = { bg = c.bg }, Folded = { fg = dim, bg = line }, FoldColumn = { fg = dim }, EndOfBuffer = { fg = pick }, NonText = { fg = mix(c.fg, c.bg, 0.72) }, Whitespace = { link = 'NonText' }, SpecialKey = { link = 'NonText' },
  Pmenu = { fg = c.fg, bg = soft }, PmenuSel = { fg = c.top, bg = pick, bold = true }, PmenuSbar = { bg = line }, PmenuThumb = { bg = main }, WildMenu = { link = 'PmenuSel' },
  Title = { fg = main, bold = true }, Directory = { fg = main }, Question = { fg = green }, MoreMsg = { fg = green }, ModeMsg = { fg = main, bold = true }, ErrorMsg = { fg = red }, WarningMsg = { fg = yellow }, Conceal = { fg = dim },
  Constant = { fg = near(yellow) }, String = { fg = near(green) }, Character = { link = 'String' }, Number = { fg = near(yellow) }, Boolean = { link = 'Number' }, Float = { link = 'Number' },
  Identifier = { fg = c.fg }, Function = { fg = mix(main, c.top, 0.35), bold = true }, Statement = { fg = main }, Operator = { fg = mix(c.fg, main, 0.5) }, Keyword = { fg = main, italic = true }, PreProc = { fg = near(violet) }, Type = { fg = near(cyan) }, Special = { fg = near(violet) }, Delimiter = { fg = mix(c.fg, c.bg, 0.25) },
  Underlined = { fg = near(blue), underline = true }, Error = { fg = red }, Todo = { fg = c.ground, bg = main, bold = true }, Added = { fg = green }, Changed = { fg = yellow }, Removed = { fg = red },
  DiffAdd = { bg = mix(c.bg, green, 0.18) }, DiffChange = { bg = mix(c.bg, yellow, 0.14) }, DiffDelete = { bg = mix(c.bg, red, 0.18) }, DiffText = { bg = mix(c.bg, yellow, 0.32) },
  DiagnosticError = { fg = red }, DiagnosticWarn = { fg = yellow }, DiagnosticInfo = { fg = near(blue) }, DiagnosticHint = { fg = near(cyan) }, DiagnosticOk = { fg = green },
  SpellBad = { undercurl = true, sp = red }, SpellCap = { undercurl = true, sp = yellow },
  ['@variable'] = { fg = c.fg }, ['@property'] = { fg = mix(c.fg, main, 0.35) }, ['@markup.heading'] = { link = 'Title' }, ['@markup.link'] = { link = 'Underlined' }, ['@markup.raw'] = { link = 'String' },
  GitSignsAdd = { fg = green }, GitSignsChange = { fg = yellow }, GitSignsDelete = { fg = red },
  TelescopeBorder = { fg = main }, TelescopeSelection = { bg = pick }, TelescopeMatching = { fg = c.top, bold = true },
  NeoTreeNormal = { fg = c.fg, bg = c.bg }, NvimTreeNormal = { fg = c.fg, bg = c.bg }, WhichKey = { fg = main }, WhichKeyDesc = { fg = c.fg }, IblIndent = { fg = line }, IblScope = { fg = pick },
}
if c.whole then
  -- a whole theme says itself what is what
  local o = c.orange
  for n, v in pairs({ Constant = { fg = o }, Number = { fg = o }, Identifier = { fg = red }, ['@variable'] = { fg = c.fg }, Function = { fg = blue }, Statement = { fg = violet }, Keyword = { fg = violet, italic = true }, PreProc = { fg = yellow }, Type = { fg = yellow }, Special = { fg = cyan }, Operator = { fg = c.fg }, ['@property'] = { fg = red } }) do S[n] = v end
end
for n, v in pairs(S) do vim.api.nvim_set_hl(0, n, v) end
for i, v in ipairs(a) do vim.g['terminal_color_' .. (i - 1)] = v end
