(first-function-with-a-long-name "abc
def"
                                 second-long-argument-name-to-force-a-line-break
                                 third-long-argument-name-to-force-a-line-break)

(first-function-with-a-long-name first-long-argument-name-to-force-a-line-break
                                 "abc
def"
                                 second-long-argument-name-to-force-a-line-break
                                 third-long-argument-name-to-force-a-line-break)

(io:format "~p~n
"
           (list first-long-argument-name-to-force-a-line-break
                 second-long-argument-name-to-force-a-line-break))

(defun first-long-function-name-to-force-a-line-break (first-argument)
  "Multi-line
docstring line two
   line three indented"
  (first-body-form-with-a-long-name first-argument))
