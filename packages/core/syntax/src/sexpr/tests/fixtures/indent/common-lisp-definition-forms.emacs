(define-symbol-macro foo
    (bar))

(define-symbol-macro some-symbol-macro-name
    (some-expansion-function with-long-arguments and-more-arguments))

(defsetf foo (x)
    (v)
  `(set-foo ,x ,v))

(defsetf some-accessor (object)
    (new-value)
  (declare (ignore object))
  `(set-some-accessor ,new-value))

(define-condition my-error
    (error)
  ((msg :initarg :msg :reader msg))
  (:report
   (lambda (c s)
     (format s "~a" (msg c)))))

(define-condition my-long-condition-name
    (error warning-base-condition)
  ((message :initarg :message))
  (:documentation "x"))
