(defmodule first-long-module-name-to-force-a-line-break
  (export (function-one 1)
          (function-two 2)
          (function-three 3)
          (function-four 4)
          (function-five 5))
  (import
   (from lists
         (map 2)
         (filter 2)
         (foldl 3)
         (foldr 3)
         (reverse 1)
         (sort 2)
         (member 2)))
  (doc
   "Module documentation long enough that the line has to break somewhere really."))

(defrecord first-long-record-name-to-force-a-line-break
  (first-field-with-a-long-name 'undefined)
  (second-field-with-a-long-name 0)
  (third-field-with-a-long-name (list)))

(defrecord person name age)

(deftest first-long-test-name-to-force-a-line-break
  (is
   (== (first-function-under-test-with-a-long-name 1)
       (second-function-with-a-long-name 2)))
  (is-equal expected-value-with-a-long-name
            (actual-function-under-test-with-a-long-name 3)))

(defflavor first-long-flavor-name-to-force-a-line-break
    (first-instance-variable-with-a-long-name
     second-instance-variable-with-a-long-name)
    (first-component-with-a-long-name)
  (gettable-instance-variables))

(define-function first-long-function-name-to-force-a-line-break
  (first-argument-with-a-long-name second-argument-with-a-long-name)
  (first-body-form-with-a-long-name first-argument-with-a-long-name)
  (second-body-form-with-a-long-name second-argument-with-a-long-name))

(define-macro first-long-macro-name-to-force-a-line-break
  (first-argument-with-a-long-name second-argument-with-a-long-name)
  (first-body-form-with-a-long-name first-argument-with-a-long-name)
  (second-body-form-with-a-long-name second-argument-with-a-long-name))

(define-module first-long-module-name-to-force-a-line-break
  (export (function-one 1) (function-two 2) (function-three 3))
  (import (from lists (map 2))))

(extend-module first-long-module-name-to-force-a-line-break
               ((export (function-one 1) (function-two 2) (function-three 3))))

(define first-long-definition-name-to-force-a-line-break
  (first-argument-with-a-long-name second-argument-with-a-long-name)
  (first-body-form-with-a-long-name first-argument-with-a-long-name))

(defun first-long-function-name-to-force-a-line-break (first-argument-with-a-long-name
                                                       second-argument-with-a-long-name)
  (first-body-form-with-a-long-name first-argument-with-a-long-name)
  (second-body-form-with-a-long-name second-argument-with-a-long-name))

(defun first-long-function-name-to-force-a-line-break (((tuple 'ok value))
                                                       (use-the-value-with-a-long-function-name
                                                        value)
                                                       (log-the-value-with-a-long-name
                                                        value))
  (((tuple 'error reason)) (fail-with-a-long-function-name reason)
   (log-the-reason-with-a-long-name reason)))

(defmacro first-long-macro-name-to-force-a-line-break (first-argument-with-a-long-name
                                                       second-argument-with-a-long-name)
  (first-body-form-with-a-long-name first-argument-with-a-long-name)
  (second-body-form-with-a-long-name second-argument-with-a-long-name))

(defsyntax first-long-syntax-name-to-force-a-line-break
  ((first-pattern-with-a-long-name)
   (first-expansion-with-a-long-name first-pattern-with-a-long-name))
  ((second-pattern-with-a-long-name)
   (second-expansion-with-a-long-name second-pattern-with-a-long-name)))

(defspec first-long-spec-name-to-force-a-line-break
  ((first-type-with-a-long-name) (second-type-with-a-long-name))
  (return-type-with-a-long-name))

(def first-long-name-to-force-a-line-break
     second-long-name-to-force-a-line-break
     third-long-name-to-force-a-line-break)
