(with-open [f (io.open p)]
  (when f
    (f:read :a)))
