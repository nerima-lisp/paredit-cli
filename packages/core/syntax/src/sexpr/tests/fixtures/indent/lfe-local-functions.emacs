(flet ((first-local-function (first-argument second-argument)
                             (first-body-form-with-a-long-name first-argument)
                             (second-body-form-with-a-long-name second-argument))
       (second-local-function (argument)
                              (body-form-with-a-long-function-name argument)))
  (first-local-function first-long-argument-name-to-force-a-line-break
                        second-long-argument-name-to-force-a-line-break)
  (second-local-function third-long-argument-name-to-force-a-line-break))

(flet*
    ((first-local-function (first-argument second-argument)
                           (first-body-form-with-a-long-name first-argument)
                           (second-body-form-with-a-long-name second-argument))
     (second-local-function (argument)
                            (body-form-with-a-long-function-name argument)))
  (first-local-function first-long-argument-name-to-force-a-line-break
                        second-long-argument-name-to-force-a-line-break))

(fletrec
    ((first-local-function (first-argument second-argument)
                           (first-body-form-with-a-long-name first-argument)
                           (second-body-form-with-a-long-name second-argument))
     (second-local-function (argument)
                            (body-form-with-a-long-function-name argument)))
  (first-local-function first-long-argument-name-to-force-a-line-break
                        second-long-argument-name-to-force-a-line-break))

(let-function
    ((first-local-function
      (lambda (first-argument second-argument)
        (first-body-form-with-a-long-name first-argument second-argument)))
     (second-local-function
      (lambda (argument)
        (body-form-with-a-long-function-name argument))))
  (first-local-function first-long-argument-name-to-force-a-line-break
                        second-long-argument-name-to-force-a-line-break))

(letrec-function
    ((first-local-function
      (lambda (first-argument second-argument)
        (first-body-form-with-a-long-name first-argument second-argument)))
     (second-local-function
      (lambda (argument)
        (body-form-with-a-long-function-name argument))))
  (first-local-function first-long-argument-name-to-force-a-line-break
                        second-long-argument-name-to-force-a-line-break))

(macrolet ((first-local-macro (first-argument second-argument)
                              (list 'first-body-form-with-a-long-name
                                    first-argument
                                    second-argument))
           (second-local-macro (argument)
                               (list 'body-form-with-a-long-function-name
                                     argument)))
  (first-local-macro first-long-argument-name-to-force-a-line-break
                     second-long-argument-name-to-force-a-line-break))

(let-macro
    ((first-local-macro (first-argument second-argument)
                        (list 'first-body-form-with-a-long-name
                              first-argument
                              second-argument)))
  (first-local-macro first-long-argument-name-to-force-a-line-break
                     second-long-argument-name-to-force-a-line-break))
