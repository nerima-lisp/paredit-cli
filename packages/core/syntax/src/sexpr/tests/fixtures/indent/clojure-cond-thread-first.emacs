(cond-> x
  (pos? x)
  inc
  (even? x)
  (* 2))
