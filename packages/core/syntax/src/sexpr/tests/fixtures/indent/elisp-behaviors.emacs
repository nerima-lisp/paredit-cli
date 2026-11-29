(defsubst extraordinarily-long-function-name-for-indentation-testing
    (argument)
  "A sufficiently long docstring to prevent the whole definition from becoming compact."
  (message argument))
(cl-block extraordinarily-long-block-name-for-indentation-testing
  (message
   "A sufficiently long expression to prevent the form from becoming compact."))
(cl-destructuring-bind (first second third)
    extraordinarily-long-expression-for-indentation-testing
  (message first second third))
(macroexp-let2 predicate
    variable
    extraordinarily-long-expression-for-indentation-testing
  (message variable))
(ignore-errors
  (message
   "A sufficiently long expression to prevent the form from becoming compact."))
(cl-case extraordinarily-long-expression-for-indentation-testing
  (first
   (message "A sufficiently long expression to force a multiline clause.")
   nil))
(cl-loop for item in extraordinarily-long-list-for-indentation-testing
         collect item
         collect item)
(cond
 ((null extraordinarily-long-expression-for-indentation-testing)
  (message "A sufficiently long expression to force a multiline clause.")
  nil))
(pcase extraordinarily-long-expression-for-indentation-testing
  (first
   (message "A sufficiently long expression to force a multiline clause.")
   nil))
(throw 'extraordinarily-long-tag-for-indentation-testing
       extraordinarily-long-value-for-indentation-testing)
(use-package extraordinarily-long-package-name-for-indentation-testing
  :config
  extraordinarily-long-value-for-indentation-testing)
(cond
 (when
     extraordinarily-long-first-argument-for-testing
   extraordinarily-long-second-argument-for-testing
   extraordinarily-long-third-argument-for-testing))
(pcase x
  (when
      extraordinarily-long-first-argument-for-testing
    extraordinarily-long-second-argument-for-testing
    extraordinarily-long-third-argument-for-testing))
(cond
 (if
     extraordinarily-long-first-argument-for-testing
     extraordinarily-long-second-argument-for-testing
   extraordinarily-long-third-argument-for-testing)
 (let
     extraordinarily-long-first-argument-for-testing
   extraordinarily-long-second-argument-for-testing
   extraordinarily-long-third-argument-for-testing)
 (save-excursion
   extraordinarily-long-first-argument-for-testing
   extraordinarily-long-second-argument-for-testing
   extraordinarily-long-third-argument-for-testing))
