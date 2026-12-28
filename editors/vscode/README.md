# difficulty for VS Code

Highlighting, `//` comments, bracket pairs and tab indentation for `.dif` files. No code, no
build step: link or copy this folder into the extensions folder and restart VS Code.

```sh
ln -s "$PWD" ~/.vscode/extensions/difficulty.dif-0.1.0     # run in editors/vscode
```

The grammar `syntaxes/dif.tmLanguage.json` is a plain TextMate grammar; Sublime Text and
JetBrains IDEs can load it as a TextMate bundle.

There is no format command: `dif fmt file.dif` in a terminal writes the file in the one form.
