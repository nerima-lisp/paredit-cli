(cond->> x
  (pos? x)
  (map inc)
  (even? x)
  (filter odd?))
