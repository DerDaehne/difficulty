;;; emacs.el --- check dif-mode against the shared sample  -*- lexical-binding: t; -*-

;; emacs -Q --batch -l editors/check/emacs.el [FILE.dif…]
;; Byte-compiles the mode, compares its faces with editors/sample/expected.tsv,
;; re-indents the sample and the FILE arguments to compare them with what is written,
;; and runs `dif-format' with the `dif' of target/debug.

;;; Code:

(require 'bytecomp)

(defconst dif-check-root
  (file-name-directory (directory-file-name (file-name-directory load-file-name))))

(defconst dif-check-classes
  '((font-lock-keyword-face . "keyword")
    (font-lock-constant-face . "constant")
    (font-lock-type-face . "type")
    (font-lock-builtin-face . "builtin")
    (font-lock-function-name-face . "function")
    (font-lock-variable-name-face . "parameter")
    (font-lock-string-face . "string")
    (font-lock-comment-face . "comment")
    (font-lock-comment-delimiter-face . "comment")
    (dif-variant-face . "variant")
    (dif-module-face . "module")
    (dif-field-face . "field")
    (dif-number-face . "number")
    (dif-escape-face . "escape")
    (dif-interpolation-face . "interpolation")
    (dif-operator-face . "operator")))

(defun dif-check-compile ()
  "Byte-compile the mode into a temporary file; a warning fails."
  (let* ((compiled (make-temp-file "dif-mode" nil ".elc"))
         (byte-compile-dest-file-function (lambda (_) compiled))
         (byte-compile-error-on-warn t)
         (ok (byte-compile-file (expand-file-name "emacs/dif-mode.el" dif-check-root))))
    (when ok (load compiled nil t))
    (delete-file compiled)
    (message "emacs: byte-compile %s" (if ok "without warnings" "FAILED"))
    ok))

(defun dif-check-class (position)
  (let ((face (get-text-property position 'face)))
    (when (consp face) (setq face (car face)))
    (if face (or (cdr (assq face dif-check-classes)) (symbol-name face)) "plain")))

(defun dif-check-position (line snippet)
  "Return the buffer position of the token marked in SNIPPET on LINE, and its length."
  (string-match "\\`\\(.*?\\)⟦\\(.*?\\)⟧\\(.*\\)\\'" snippet)
  (let ((before (match-string 1 snippet))
        (token (match-string 2 snippet))
        (after (match-string 3 snippet)))
    (goto-char (point-min))
    (forward-line (1- line))
    (when (search-forward (concat before token after) (line-end-position) t)
      (cons (+ (match-beginning 0) (length before)) (length token)))))

(defun dif-check-sample ()
  (let ((checked 0) (wrong 0)
        (rows (with-temp-buffer
                (insert-file-contents (expand-file-name "sample/expected.tsv" dif-check-root))
                (split-string (buffer-string) "\n" t))))
    (with-temp-buffer
      (insert-file-contents (expand-file-name "sample/main.dif" dif-check-root))
      (dif-mode)
      (font-lock-ensure)
      (dolist (row rows)
        (pcase-let* ((`(,line ,class ,snippet) (split-string row "\t"))
                     (found (dif-check-position (string-to-number line) snippet)))
          (dolist (position (if found (list (car found) (+ (car found) (cdr found) -1)) '(nil)))
            (let ((got (if position (dif-check-class position) "(text not found)")))
              (setq checked (1+ checked))
              (unless (equal got class)
                (setq wrong (1+ wrong))
                (message "line %s %s: expected %s, got %s" line snippet class got)))))))
    (message "emacs: %d positions checked, %d wrong" checked wrong)
    (and (> checked 0) (= wrong 0))))

(defun dif-check-indent (files)
  (let ((differing 0))
    (dolist (file files)
      (with-temp-buffer
        (insert-file-contents file)
        (dif-mode)
        (let ((written (split-string (buffer-string) "\n")))
          (let ((inhibit-message t))
            (indent-region (point-min) (point-max)))
          (let ((line 0))
            (dolist (text (split-string (buffer-string) "\n"))
              (setq line (1+ line))
              (unless (equal (string-trim-right text) (string-trim-right (pop written)))
                (setq differing (1+ differing))
                (message "%s:%d: indented as %S" file line text)))))))
    (message "emacs: %d files re-indented, %d lines differ" (length files) differing)
    (= differing 0)))

(defconst dif-check-messy "void main() {\nint x=1\n    if x>0 {\nprint( x )\n}\n}\n")
(defconst dif-check-tidy "void main() {\n\tint x = 1\n\tif x > 0 { print(x) }\n}\n")
(defconst dif-check-broken "void main() {\nint x=\n}\n")

(defun dif-check-saved (text on-save)
  "What a file holds after TEXT is saved with `dif-format-on-save' set to ON-SAVE."
  (let ((file (make-temp-file "dif-check" nil ".dif"))
        (dif-format-on-save on-save))
    (unwind-protect
        (with-current-buffer (find-file-noselect file)
          (dif-mode)
          (insert text)
          (let ((inhibit-message t)) (save-buffer))
          (kill-buffer)
          (with-temp-buffer
            (insert-file-contents file)
            (buffer-string)))
      (delete-file file))))

(defun dif-check-formatted (text)
  "The buffer and the message after `dif-format' on TEXT."
  (with-temp-buffer
    (insert text)
    (dif-mode)
    (let* ((inhibit-message t)
           (said (dif-format)))
      (cons (buffer-string) said))))

(defun dif-check-format ()
  (let* ((bin (expand-file-name "../target/debug" dif-check-root))
         (exec-path (cons bin exec-path))
         (broken (dif-check-formatted dif-check-broken))
         (results
          `(("dif-format" . ,(equal (car (dif-check-formatted dif-check-messy)) dif-check-tidy))
            ("a syntax error keeps the text" . ,(equal (car broken) dif-check-broken))
            ("a syntax error is reported"
             . ,(string-match-p "error\\[S1\\]" (format "%s" (cdr broken))))
            ("format on save" . ,(equal (dif-check-saved dif-check-messy t) dif-check-tidy))
            ("saving as written" . ,(equal (dif-check-saved dif-check-messy nil) dif-check-messy))
            ("saving a syntax error" . ,(equal (dif-check-saved dif-check-broken t) dif-check-broken))
            ("no dif keeps the text"
             . ,(let ((exec-path nil))
                  (equal (dif-check-saved dif-check-messy t) dif-check-messy)))))
         (wrong (delq nil (mapcar (lambda (r) (unless (cdr r) (car r))) results))))
    (dolist (name wrong)
      (message "format: %s FAILED" name))
    (message "emacs: %d format cases checked, %d wrong" (length results) (length wrong))
    (not wrong)))

(let ((ok (dif-check-compile)))
  (when ok
    (setq ok (dif-check-sample))
    (setq ok (and (dif-check-indent
                   (cons (expand-file-name "sample/main.dif" dif-check-root)
                         command-line-args-left))
                  ok))
    (setq ok (and (dif-check-format) ok)))
  (setq command-line-args-left nil)
  (kill-emacs (if ok 0 1)))
;;; emacs.el ends here
