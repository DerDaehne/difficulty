-- nvim -u NONE -i NONE --headless -l editors/check/nvim.lua [FILE.dif…]
-- Compares the syntax groups with editors/sample/expected.tsv; the sample and the
-- FILE arguments are re-indented and compared with what is written.
local root = vim.fs.dirname(vim.fs.dirname(vim.fs.abspath(arg[0])))
vim.opt.runtimepath:prepend(root .. "/vim")
vim.cmd("filetype plugin indent on | syntax on")

local classes = {
	difKeyword = "keyword", difAs = "keyword", difBoolean = "constant", difConstant = "constant",
	difConst = "constant", difType = "type", difVariant = "variant", difFunction = "function",
	difMethod = "function", difBuiltin = "builtin", difModule = "module", difModuleName = "module",
	difField = "field", difFieldName = "field", difParameter = "parameter", difOperator = "operator",
	difNumber = "number", difFloat = "number", difString = "string", difEscape = "escape",
	difInterpDelim = "interpolation", difComment = "comment",
}

local function class_at(line, column)
	local name = vim.fn.synIDattr(vim.fn.synID(line, column, 0), "name")
	return classes[name] or "plain"
end

local function check_sample()
	vim.cmd.edit(root .. "/sample/main.dif")
	local checked, wrong = 0, 0
	for row in io.lines(root .. "/sample/expected.tsv") do
		local line, class, snippet = row:match("^(%d+)\t(%a+)\t(.+)$")
		local before, token, after = snippet:match("^(.-)⟦(.-)⟧(.*)$")
		local start = vim.fn.getline(tonumber(line)):find(before .. token .. after, 1, true)
		local first = start and start + #before
		for _, column in ipairs(first and { first, first + #token - 1 } or { 0 }) do
			local got = first and class_at(tonumber(line), column) or "(text not found)"
			checked = checked + 1
			if got ~= class then
				wrong = wrong + 1
				print(("line %s %s: expected %s, got %s"):format(line, snippet, class, got))
			end
		end
	end
	print(("nvim: %d positions checked, %d wrong"):format(checked, wrong))
	return checked > 0 and wrong == 0
end

local function check_indent(files)
	local differing = 0
	for _, file in ipairs(files) do
		vim.cmd.edit(vim.fn.fnameescape(file))
		local written = vim.api.nvim_buf_get_lines(0, 0, -1, false)
		vim.cmd("silent normal! gg=G")
		for i, text in ipairs(vim.api.nvim_buf_get_lines(0, 0, -1, false)) do
			if text ~= written[i] then
				differing = differing + 1
				print(("%s:%d: indented as %q"):format(file, i, text))
			end
		end
		vim.cmd("edit!")
	end
	print(("nvim: %d files re-indented, %d lines differ"):format(#files, differing))
	return differing == 0
end

local ok = check_sample()
ok = check_indent({ root .. "/sample/main.dif", unpack(arg) }) and ok
io.write("\n")
os.exit(ok and 0 or 1)
