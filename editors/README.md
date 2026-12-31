# Editors

Highlighting, indentation (one tab per level) and `//` comments for `.dif` files in Vim, Neovim, Emacs
and VS Code. The commands run in the root folder of the repository. In an unpacked release archive, run
them in its folder: `editors/` is there too.

Vim, Neovim and Emacs format with `dif fmt`, so `dif` has to be in your `PATH`. In Vim and Neovim, `gq`
formats the whole file (`gqq` too). In Emacs, `M-x dif-format` does it, and with
`(setq dif-format-on-save t)` every save. If the file has a syntax error, the text stays as it is. VS Code
has no command for it; `dif fmt file.dif` in the terminal formats the file.

## Vim and Neovim

As a package, linked (Vim: `~/.vim/pack` in place of `~/.local/share/nvim/site/pack`):

```sh
mkdir -p ~/.local/share/nvim/site/pack/dif/start && ln -s "$PWD/editors/vim" ~/.local/share/nvim/site/pack/dif/start/dif
```

With lazy.nvim:

```lua
{ dir = "/path/to/difficulty/editors/vim", ft = "dif", init = function() vim.filetype.add({ extension = { dif = "dif" } }) end }
```

## Emacs

In your configuration, either from the clone

```elisp
(use-package dif-mode :load-path "/path/to/difficulty/editors/emacs")
```

or, from Emacs 29 on, as a package:

```elisp
(package-vc-install '(dif-mode :url "https://github.com/DerDaehne/difficulty" :lisp-dir "editors/emacs"))
```

## VS Code

The grammar in [vscode](vscode/README.md) also fits Sublime Text and JetBrains.

```sh
ln -s "$PWD/editors/vscode" ~/.vscode/extensions/difficulty.dif-0.1.0
```

## Tree-sitter: Neovim, Helix, Emacs

[tree-sitter-dif](tree-sitter-dif) really parses `.dif` files instead of looking for words, so some places
get a more exact colour. The generated parser is included; you only need a C compiler. It has ABI 14, which
Emacs 29 and 30 load too.

Neovim (in place of `editors/vim` or next to it):

```sh
site=~/.local/share/nvim/site
mkdir -p $site/parser $site/queries
cc -shared -fPIC -O2 -I editors/tree-sitter-dif/src editors/tree-sitter-dif/src/*.c -o $site/parser/dif.so
ln -s "$PWD/editors/tree-sitter-dif/queries" $site/queries/dif
```

```lua
vim.filetype.add({ extension = { dif = "dif" } })
vim.api.nvim_create_autocmd("FileType", { pattern = "dif", callback = function() vim.treesitter.start() end })
```

Helix, which has other names for some classes:

```sh
helix=~/.config/helix/runtime
mkdir -p $helix/grammars $helix/queries/dif
cc -shared -fPIC -O2 -I editors/tree-sitter-dif/src editors/tree-sitter-dif/src/*.c -o $helix/grammars/dif.so
sed 's/@module/@namespace/g; s/@number/@constant.numeric/g; s/@boolean/@constant.builtin.boolean/g
	s/@property/@variable.other.member/g; s/@string.escape/@constant.character.escape/g' \
	editors/tree-sitter-dif/queries/highlights.scm > $helix/queries/dif/highlights.scm
```

```toml
# ~/.config/helix/languages.toml
[[language]]
name = "dif"
scope = "source.dif"
file-types = ["dif"]
comment-token = "//"
indent = { tab-width = 4, unit = "\t" }
```

Emacs from 29 on loads the library for `treesit`. There is no mode of its own for it yet; `dif-mode` does the
colours.

```sh
mkdir -p ~/.emacs.d/tree-sitter
cc -shared -fPIC -O2 -I editors/tree-sitter-dif/src editors/tree-sitter-dif/src/*.c -o ~/.emacs.d/tree-sitter/libtree-sitter-dif.so
```

## Checks

All of them are checked by hand against [the same sample file](sample/main.dif):

- Neovim: `nvim -u NONE --headless -l editors/check/nvim.lua`
- `gq` in Vim and Neovim (after `cargo build`): `vim -Nu NONE -i NONE -es -S editors/check/format.vim`,
  `nvim -u NONE -i NONE --headless -S editors/check/format.vim`
- Emacs (after `cargo build`): `emacs -Q --batch -l editors/check/emacs.el`
- TextMate: `node editors/check/textmate.js` (needs `vscode-textmate` and `vscode-oniguruma`)
- Tree-sitter in Neovim: `nvim -u NONE --headless -l editors/check/tree-sitter.lua dif.so`
- Tree-sitter: `node editors/check/tree-sitter.js` (needs the `tree-sitter` CLI and `cargo build`) checks that
  the parser fits `grammar.js` and parses every valid program of the repository. After a change to
  `grammar.js`: `tree-sitter generate --abi 14` in `editors/tree-sitter-dif`.
