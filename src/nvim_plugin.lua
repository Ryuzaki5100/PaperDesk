-- Written by PaperDesk. Wears the desktop's colours, and changes with them. Settings, Shell, "Nvim's colors" turns it off.
local at = vim.env.PAPERDESK_COLORS
if not at or vim.g.paperdesk then return end
vim.g.paperdesk = true
local function wear() pcall(vim.cmd.colorscheme, 'paperdesk') end
vim.api.nvim_create_autocmd('VimEnter', { once = true, callback = function()
  wear()
  vim.schedule(wear)
  local w = (vim.uv or vim.loop).new_fs_poll()
  -- another colour that was chosen by hand stays
  if w then w:start(at, 700, vim.schedule_wrap(function() if vim.g.colors_name == 'paperdesk' then wear() end end)) end
end })
