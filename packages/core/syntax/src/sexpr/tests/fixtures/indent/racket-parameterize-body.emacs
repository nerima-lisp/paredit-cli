(parameterize ([current-output-port (open-output-string)])
  (displayln "hidden")
  (get-output-string (current-output-port)))
