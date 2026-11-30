(prog1
    (foo)
  (bar)
  (baz))

(prog1
    (some-function-name-that-is-long argument-number-one
                                     argument-number-two
                                     argument-number-three)
  (print 1))

(prog2
    (foo)
    (bar)
  (baz))

(locally
    (declare (optimize speed))
  (foo)
  (bar))

(with-slots (a b)
    point
  (foo)
  (bar))

(with-slots (a b)
    (make-instance-with-a-rather-long-initialization-expression :a 1 :b 2)
  (foo))

(with-accessors ((px point-x) (py point-y))
    point
  (+ px py)
  (foo))

(unwind-protect (foo)
  (cleanup-1)
  (cleanup-2))

(unwind-protect
     (some-operation-that-needs-cleanup argument-number-one
                                        argument-number-two
                                        argument-three)
  (cleanup))

(with-standard-io-syntax (print 1)
                         (print 2))

(print-unreadable-object (object stream :type t :identity t)
  (format stream "~a" 1)
  (foo))

(defun f (x)
  (prog1
      (foo x)
    (bar x)))
