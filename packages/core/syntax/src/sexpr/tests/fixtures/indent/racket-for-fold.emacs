(for/fold ([sum 0] [count 0] #:result (/ sum count))
          ([x (in-list xs)])
  (values (+ sum x) (+ count 1)))
