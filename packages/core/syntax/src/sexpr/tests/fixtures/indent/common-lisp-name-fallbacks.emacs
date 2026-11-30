(with-lock-held
    (the-lock-with-a-long-name-to-force-a-break another-long-argument-name)
  (foo)
  (bar))

(with-foo-bar
    (aaaaaaaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbbbbbbbbb
                           ccccccccccccccccccccccc
                           dddddddddd)
  (foo))

(do-symbols
    (symbol-variable-with-long-name package-designator-with-long-name
                                    result-form)
  (print symbol-variable-with-long-name)
  (foo))

(without-interrupts
    (foo-with-a-long-name argument-one
                          argument-two
                          argument-three
                          argument-four)
  (bar))

(defwrapper foo (x) (bar) (baz))

(deftest some-test-name-that-is-fairly-long-so-it-breaks
    ()
  (is (equal 1 1))
  (is (equal 2 2)))

(defun f ()
  (define-something some-name-that-is-long
      (some-argument-list with-items)
    (body-form-one)
    (body-form-two)))

(return
  (values the-first-result-with-a-long-name
          the-second-result-with-a-long-name
          the-third))

(unwind-protect
     (progn
       (some-operation-that-needs-cleanup argument-number-one
                                          argument-number-two)
       (more))
  (cleanup))
