;;; dif-mode.el --- Major mode for difficulty (.dif)  -*- lexical-binding: t; -*-

;; Version: 0.1.0
;; Package-Requires: ((emacs "27.1"))
;; Keywords: languages

;;; Commentary:

;; Font-lock, tab indentation and `//' comments for difficulty.
;; `M-x dif-format' runs `dif fmt' over the buffer; `dif-format-on-save' does it on every save.
;; Install: put this file on `load-path' and (require 'dif-mode).

;;; Code:

(defconst dif-keywords
  '("const" "struct" "enum" "if" "else" "while" "for" "in" "break" "continue"
    "return" "switch" "case" "default" "try" "or" "mut" "use" "pub" "test"
    "extern" "void" "self" "defer"))

(defconst dif-context-keywords '("as"))

(defconst dif-constants '("true" "false" "none" "some" "ok" "err"))

(defconst dif-types
  '("int" "i8" "i16" "i32" "u8" "u16" "u32" "u64" "f32" "f64" "bool" "str" "rune" "map"))

(defconst dif-builtins '("print" "range" "repeat" "assert" "assert_panic"))

(defgroup dif nil
  "Editing difficulty source files."
  :group 'languages)

(defcustom dif-format-on-save nil
  "Whether saving a buffer runs `dif-format' first."
  :type 'boolean)

(defface dif-variant-face '((t :inherit font-lock-constant-face)) "Variant of an enum.")
(defface dif-module-face '((t :inherit font-lock-type-face)) "Module name.")
(defface dif-field-face '((t :inherit font-lock-variable-name-face)) "Field of a struct.")
(defface dif-number-face '((t :inherit font-lock-constant-face)) "Number.")
(defface dif-escape-face '((t :inherit font-lock-warning-face)) "Escape in a string.")
(defface dif-interpolation-face '((t :inherit font-lock-preprocessor-face))
  "Braces around an interpolated expression.")
(defface dif-operator-face '((t :inherit font-lock-keyword-face)) "`?' and `|' in types, and `!'.")

(defconst dif--name "[a-z_][A-Za-z0-9_]*")

(defconst dif--capitalised "[A-Z][A-Za-z0-9_]*")

(defconst dif--parameter
  (concat "\\(?:\\_<" (regexp-opt dif-types) "\\|\\_<" dif--capitalised
          "\\|\\_<c\\.\\(?:long\\|size\\)\\|[])]\\)"
          "[ \t]+\\(" dif--name "\\)[ \t]*[,):{]")
  "A name after a type and before `,', `)', `:' or `{'.")

(defconst dif--type-parameters
  (concat "\\[\\(?:ordered \\)?" dif--capitalised
          "\\(?:, \\(?:ordered \\)?" dif--capitalised "\\)*\\](")
  "The type parameters after the name of a generic function.")

(defun dif--string-delimiter (position)
  "The delimiter of the string around POSITION, nil outside of strings."
  (save-excursion (save-match-data (nth 3 (syntax-ppss position)))))

(defconst dif--rune "'\\(?:\\\\u{[0-9a-fA-F]+}\\|\\\\.\\|[^'\\\n]\\)'")

(defun dif--string-parts ()
  "Move from behind a `\"' to behind the `\"' that ends its string.
Return the values and strings inside as lists (KIND START END), outermost first."
  (let (parts)
    (while (progn (skip-chars-forward "^\"\\\\{\n")
                  (memq (char-after) '(?\\ ?{)))
      (cond
       ((eq (char-after) ?{) (setq parts (append (dif--value-parts) parts)))
       ((looking-at "\\\\u{[0-9a-fA-F]+}\\|\\\\.") (goto-char (match-end 0)))
       (t (forward-char))))
    (when (eq (char-after) ?\") (forward-char))
    parts))

(defun dif--value-parts ()
  "Move from the `{' of a string to behind its `}', or to the end of the line.
Return what `dif--string-parts' returns, this value included."
  (let ((open (point)) (depth 0) parts)
    (while (progn (forward-char)
                  (skip-chars-forward "^\"'{}\n")
                  (let ((start (point)))
                    (pcase (char-after)
                      (?\" (forward-char)
                           (setq parts (append (dif--string-parts) parts))
                           (push (list 'string start (point)) parts)
                           (backward-char))
                      (?' (when (looking-at dif--rune)
                            (goto-char (1- (match-end 0)))
                            (push (list 'string start (1+ (point))) parts)))
                      (?{ (setq depth (1+ depth)))
                      (?} (setq depth (1- depth)))))
                  (not (or (eolp) (< depth 0)))))
    ;; without its `}' the quotes are those of the code around it
    (when (eq (char-after) ?})
      (forward-char)
      (cons (list 'value open (point)) parts))))

(defun dif--fontify-values (limit)
  "Give the code inside the strings before LIMIT the faces of code; match nothing."
  (while (search-forward "\"" limit t)
    (when (eq (nth 8 (save-excursion (syntax-ppss))) (1- (point)))
      (pcase-dolist (`(,kind ,start ,end) (dif--string-parts))
        (if (eq kind 'string)
            (put-text-property start end 'face 'font-lock-string-face)
          (put-text-property start end 'face nil)
          (put-text-property start (1+ start) 'face 'dif-interpolation-face)
          (put-text-property (1- end) end 'face 'dif-interpolation-face)))))
  nil)

(defun dif--match-escape (limit)
  "Find the next escape of a string or rune before LIMIT."
  (let (found)
    (while (and (not found)
                (re-search-forward "\\\\\\(?:[ntr\\\\\"'{}0]\\|u{[0-9a-fA-F]+}\\)" limit t))
      (setq found (memq (dif--string-delimiter (match-beginning 0))
                        '(?\" ?'))))
    found))

(defun dif--match-parameter (limit)
  "Find the next parameter before LIMIT; the names of a `for' line are none."
  (let (found)
    (while (and (not found) (re-search-forward dif--parameter limit t))
      (setq found (not (save-excursion
                         (goto-char (match-beginning 0))
                         (save-match-data
                           (looking-back "\\_<for[ \t]+" (line-beginning-position))))))
      ;; what follows the name also ends the next match
      (goto-char (match-end 1)))
    found))

(defconst dif-font-lock-keywords
  `((dif--fontify-values)
    (dif--match-escape 0 'dif-escape-face t)
    ;; `use net.http as h'
    ("^[ \t]*use\\_>.*?\\_<\\(as\\)\\_>" 1 font-lock-keyword-face)
    ("^[ \t]*\\(use\\)\\_>"
     (1 font-lock-keyword-face)
     (,(concat "\\_<" dif--name "\\_>") nil nil (0 'dif-module-face)))
    ;; `c.int n', `c.size(n)': the types of std.c
    ("\\_<\\(c\\)\\.\\(int\\|long\\|size\\)\\(?:[](]\\|[ \t]+[A-Za-z_]\\)"
     (1 'dif-module-face) (2 font-lock-type-face))
    ;; methods and fields come before the words: `s.repeat(2)' is no builtin
    (,(concat "\\.\\(" dif--name "\\)(") 1 font-lock-function-name-face)
    (,(concat "\\.\\(" dif--name "\\)\\_>") 1 'dif-field-face)
    (,(regexp-opt dif-keywords 'symbols) . font-lock-keyword-face)
    (,(regexp-opt dif-constants 'symbols) . font-lock-constant-face)
    (,(regexp-opt dif-types 'symbols) . font-lock-type-face)
    (,(regexp-opt dif-builtins 'symbols) . font-lock-builtin-face)
    ("\\([?!]\\)[ \t]*[][A-Za-z_]" 1 'dif-operator-face)
    ("[])A-Za-z0-9_]\\(|\\)[[A-Za-z_]" 1 'dif-operator-face)
    (,(concat "\\_<\\(" dif--name "\\)\\(?:(\\|" dif--type-parameters "\\)")
     1 font-lock-function-name-face)
    (dif--match-parameter 1 font-lock-variable-name-face)
    (,(concat "\\(?:[{,]\\|^\\)[ \t]*\\(" dif--name "\\)[ \t]*:") 1 'dif-field-face)
    (,(concat "\\_<\\(" dif--name "\\)\\.[A-Z]") 1 'dif-module-face)
    (,(concat "\\_<" dif--capitalised "\\.\\(" dif--capitalised "\\)") 1 'dif-variant-face)
    ("\\_<[A-Z][A-Z0-9_]+\\_>" . font-lock-constant-face)
    (,(concat "\\_<" dif--capitalised "\\_>") . font-lock-type-face)
    (,(concat "\\_<\\(?:0x[0-9a-fA-F][0-9a-fA-F_]*\\|0o[0-7][0-7_]*\\|0b[01][01_]*\\|"
              "[0-9][0-9_]*\\(?:ns\\|us\\|ms\\|s\\|min\\|h\\|d\\)\\|"
              "[0-9][0-9_]*\\(?:\\.[0-9][0-9_]*\\)?\\(?:[eE][+-]?[0-9][0-9_]*\\)?\\)\\_>")
     . 'dif-number-face)))

(defvar dif-mode-syntax-table
  (let ((table (make-syntax-table)))
    (modify-syntax-entry ?_ "_" table)
    (modify-syntax-entry ?\" "\"" table)
    (modify-syntax-entry ?\\ "\\" table)
    (dolist (operator '(?+ ?- ?* ?% ?< ?> ?= ?& ?|))
      (modify-syntax-entry operator "." table))
    (modify-syntax-entry ?/ ". 12" table)
    (modify-syntax-entry ?\n ">" table)
    table))

(defun dif--backtick-syntax (position)
  "String fence syntax if the backtick at POSITION opens or closes a string."
  (let ((state (save-excursion (syntax-ppss position))))
    (cond
     ((not (nth 8 state)) (string-to-syntax "|"))
     ((and (eq t (nth 3 state))
           (save-excursion
             (goto-char position)
             (or
              ;; a raw string over several lines closes at the start of a line
              (and (looking-back "^[ \t]*" (line-beginning-position))
                   (looking-at "`[ \t]*\\(?:[.),]\\|$\\)"))
              ;; a string on one line closes on the line it opened
              (and (>= (nth 8 state) (line-beginning-position))
                   (not (eq (1+ (nth 8 state)) (line-end-position)))))))
      (string-to-syntax "|")))))

(defun dif--propertize-inner-quotes (position)
  "Let no quote inside the string that starts at POSITION end it."
  (unless (nth 8 (save-excursion (syntax-ppss position)))
    (save-excursion
      (goto-char (1+ position))
      (pcase-dolist (`(,kind ,start ,end) (dif--string-parts))
        (when (eq kind 'string)
          (put-text-property start (1+ start) 'syntax-table (string-to-syntax "."))
          (put-text-property (1- end) end 'syntax-table (string-to-syntax ".")))))
    nil))

(defconst dif--syntax-propertize
  (syntax-propertize-rules
   ("\"" (0 (dif--propertize-inner-quotes (match-beginning 0))))
   ;; a rune: '"' opens no string
   ("\\('\\)\\(?:\\\\u{[0-9a-fA-F]+}\\|\\\\.\\|[^'\\\\\n]\\)\\('\\)"
    (1 (unless (nth 8 (save-excursion (syntax-ppss (match-beginning 0))))
         (string-to-syntax "\"")))
    (2 "\""))
   ("`" (0 (dif--backtick-syntax (match-beginning 0))))))

(defun dif--statement-indentation (open)
  "Indentation of the line that starts the statement holding the bracket at OPEN."
  (save-excursion
    (goto-char open)
    (back-to-indentation)
    ;; a `{' after a parameter list over several lines belongs to its first line
    (let (inner)
      (while (progn (back-to-indentation)
                    (setq inner (nth 1 (syntax-ppss)))
                    (and inner
                         (< (save-excursion (goto-char inner) (forward-sexp) (point)) open)))
        (goto-char inner)))
    (current-indentation)))

(defun dif--continues-p ()
  "Whether the line at point continues the statement of the line before (spec 1.3)."
  (or (save-excursion (back-to-indentation) (looking-at "\\."))
      (save-excursion
        (forward-comment (- (point)))
        (and (looking-back "[-+*/%&|^<>=]\\|\\?\\?" (line-beginning-position))
             (not (nth 8 (syntax-ppss)))))))

(defun dif--target-indentation ()
  "The indentation the current line should have."
  (save-excursion
    (back-to-indentation)
    (let ((open (nth 1 (syntax-ppss))))
      (cond
       ((nth 3 (syntax-ppss)) (current-indentation))
       ((and (not (bobp)) (not (looking-at "[])}]")) (dif--continues-p))
        (dif--continuation-indentation))
       ((not open) 0)
       ;; `}' lines up with its opener, `case' with its `switch'
       ((looking-at "[])}]\\|\\(?:case\\|default\\)\\_>")
        (dif--statement-indentation open))
       (t (+ (dif--statement-indentation open) tab-width))))))

(defun dif--continuation-indentation ()
  "One tab more than the first line of the statement."
  (save-excursion
    (forward-line -1)
    (back-to-indentation)
    (if (and (not (bobp)) (dif--continues-p))
        (current-indentation)
      (+ (current-indentation) tab-width))))

(defun dif-indent-line ()
  "Indent by one tab per open bracket, `case' at the level of `switch'."
  (interactive)
  (let ((offset (- (current-column) (current-indentation))))
    (indent-line-to (dif--target-indentation))
    (when (> offset 0) (forward-char offset))))

(defun dif-format ()
  "Run `dif fmt' over the buffer; keep the text and show the message if it fails."
  (interactive)
  (save-restriction
    (widen)
    (let ((messages (make-temp-file "dif-fmt")))
      (unwind-protect
          (dif--format-with messages)
        (delete-file messages)))))

(defun dif--format-with (messages)
  "Replace the buffer by `dif fmt' of it; errors go to the file MESSAGES."
  (let ((source (current-buffer))
        (coding-system-for-read 'utf-8-unix)
        (coding-system-for-write 'utf-8-unix))
    (with-temp-buffer
      (let ((result (current-buffer)))
        (if (eql 0 (with-current-buffer source
                     (call-process-region nil nil "dif" nil (list result messages) nil "fmt" "-")))
            (with-current-buffer source
              ;; obsolete from Emacs 31 on; its successor takes another call in older ones
              (with-suppressed-warnings ((obsolete replace-buffer-contents))
                (replace-buffer-contents result)))
          (insert-file-contents messages nil nil nil t)
          (message "%s" (buffer-substring (point-min) (line-end-position))))))))

(defun dif--format-before-save ()
  (when dif-format-on-save (dif-format)))

;;;###autoload
(define-derived-mode dif-mode prog-mode "dif"
  "Major mode for editing difficulty source files."
  (setq-local font-lock-defaults '(dif-font-lock-keywords))
  (setq-local syntax-propertize-function dif--syntax-propertize)
  (setq-local comment-start "// ")
  (setq-local comment-end "")
  (setq-local indent-line-function #'dif-indent-line)
  (setq-local indent-tabs-mode t)
  (setq-local tab-width 4)
  (add-hook 'before-save-hook #'dif--format-before-save nil t))

;;;###autoload
(add-to-list 'auto-mode-alist '("\\.dif\\'" . dif-mode))

(provide 'dif-mode)
;;; dif-mode.el ends here
