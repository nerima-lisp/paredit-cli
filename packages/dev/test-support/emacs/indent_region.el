;;; indent_region.el --- indent a whole buffer for the paredit-cli oracle  -*- lexical-binding: t; -*-

;; Driven entirely by environment variables set by `emacs_oracle.rs':
;;   PAREDIT_ORACLE_INPUT    path of the file holding the buffer text
;;   PAREDIT_ORACLE_OUTPUT   path the indented text is written to
;;   PAREDIT_ORACLE_LIBRARY  library to `require' (provides the mode)
;;   PAREDIT_ORACLE_EXTRA_LIBRARIES  optional; space-separated further
;;                           libraries to `require' after LIBRARY
;;   PAREDIT_ORACLE_MODE     major-mode function to call
;;   PAREDIT_ORACLE_INDENT_FUNCTION  optional; value for `lisp-indent-function'
;;
;; Exit codes: 0 success, 3 library or mode missing (marker on stderr),
;; anything else is an Emacs error (a Lisp error in batch mode exits 255).

(defun paredit-oracle--env (name)
  (or (getenv name)
      (progn
        (message "PAREDIT-ORACLE-BAD-ENV: %s is unset" name)
        (kill-emacs 2))))

(let* ((input (paredit-oracle--env "PAREDIT_ORACLE_INPUT"))
       (output (paredit-oracle--env "PAREDIT_ORACLE_OUTPUT"))
       (library (paredit-oracle--env "PAREDIT_ORACLE_LIBRARY"))
       (extra-libraries (split-string (or (getenv "PAREDIT_ORACLE_EXTRA_LIBRARIES") "")))
       (mode (intern (paredit-oracle--env "PAREDIT_ORACLE_MODE")))
       (indent-function (getenv "PAREDIT_ORACLE_INDENT_FUNCTION")))
  (unless (require (intern library) nil t)
    (message "PAREDIT-ORACLE-MODE-MISSING: library %s (for mode %s) not found in load-path"
             library mode)
    (kill-emacs 3))
  (dolist (extra extra-libraries)
    (unless (require (intern extra) nil t)
      (message "PAREDIT-ORACLE-MODE-MISSING: library %s (for mode %s) not found in load-path"
               extra mode)
      (kill-emacs 3)))
  (unless (fboundp mode)
    (message "PAREDIT-ORACLE-MODE-MISSING: library %s loaded but mode %s is not defined"
             library mode)
    (kill-emacs 3))
  (with-temp-buffer
    (let ((coding-system-for-read 'utf-8-unix))
      (insert-file-contents input))
    (funcall mode)
    ;; Set after the mode so no mode default can re-enable tabs.
    (setq-local indent-tabs-mode nil)
    (when (and indent-function (not (string-empty-p indent-function)))
      (setq-local lisp-indent-function (intern indent-function)))
    (indent-region (point-min) (point-max))
    ;; `write-region' adds no trailing newline, so the text is exact.
    (let ((coding-system-for-write 'utf-8-unix))
      (write-region (point-min) (point-max) output nil 'silent)))
  (kill-emacs 0))
