-- nvim -u NONE -i NONE --headless -l editors/check/tree-sitter.lua PARSER.so
-- Loads the built grammar into Neovim and compares the captures of highlights.scm with
-- editors/sample/expected.tsv.
local root = vim.fs.dirname(vim.fs.dirname(vim.fs.abspath(arg[0])))

local classes = {
	comment = "comment", keyword = "keyword", ["variable.builtin"] = "keyword",
	boolean = "constant", ["constant.builtin"] = "constant", constant = "constant",
	["constant.variant"] = "variant", number = "number", ["number.float"] = "number",
	string = "string", ["string.escape"] = "escape", ["punctuation.special"] = "interpolation",
	operator = "operator", module = "module", type = "type", ["type.builtin"] = "type",
	property = "field", ["variable.parameter"] = "parameter", ["function"] = "function",
	["function.method"] = "function", ["function.builtin"] = "builtin",
}

-- The other editors look at the text before and after a name only; the tree knows its place.
local better = {
	["11 str ⟦title⟧"] = "field", -- the declaration of a field, not a variable
	["17 ⟦Square⟧("] = "variant", -- the declaration of a variant, not a type
	["112 {⟦name⟧,"] = "field", -- a field that takes the variable of its name
	["126 case ⟦Out⟧"] = "constant", -- a variant without its enum, not a type
	["144 ⟦Out⟧ else"] = "constant", -- the same as a value
}

local function class_at(buffer, line, column)
	local captures = vim.treesitter.get_captures_at_pos(buffer, line - 1, column - 1)
	local last = captures[#captures]
	return last and (classes[last.capture] or last.capture) or "plain"
end

local function check_sample(buffer)
	local checked, wrong, used = 0, 0, 0
	for row in io.lines(root .. "/sample/expected.tsv") do
		local line, class, snippet = row:match("^(%d+)\t(%a+)\t(.+)$")
		local deviation = better[line .. " " .. snippet]
		used = used + (deviation and 1 or 0)
		line, class = tonumber(line), deviation or class
		local before, token, after = snippet:match("^(.-)⟦(.-)⟧(.*)$")
		local text = vim.api.nvim_buf_get_lines(buffer, line - 1, line, true)[1]
		local start = text:find(before .. token .. after, 1, true)
		local first = start and start + #before
		for _, column in ipairs(first and { first, first + #token - 1 } or { 0 }) do
			local got = first and class_at(buffer, line, column) or "(text not found)"
			checked = checked + 1
			if got ~= class then
				wrong = wrong + 1
				print(("line %s %s: expected %s, got %s"):format(line, snippet, class, got))
			end
		end
	end
	print(("tree-sitter: %d positions checked, %d wrong, %d deviations"):format(checked, wrong, used))
	return checked > 0 and wrong == 0 and used == vim.tbl_count(better)
end

vim.treesitter.language.add("dif", { path = vim.fs.abspath(arg[1]) })
vim.treesitter.query.set("dif", "highlights",
	table.concat(vim.fn.readfile(root .. "/tree-sitter-dif/queries/highlights.scm"), "\n"))
vim.cmd.edit(root .. "/sample/main.dif")
local buffer = vim.api.nvim_get_current_buf()
vim.treesitter.start(buffer, "dif")
vim.treesitter.get_parser(buffer):parse(true)
local ok = check_sample(buffer)
io.write("\n")
os.exit(ok and 0 or 1)
