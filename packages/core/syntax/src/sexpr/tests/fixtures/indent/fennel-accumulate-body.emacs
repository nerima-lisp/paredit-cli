(accumulate [s 0 _ v (ipairs xs)]
  (when v
    (+ s v)))
