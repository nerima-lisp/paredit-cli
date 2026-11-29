(module+ test
  (require rackunit)
  (check-equal? (classify -1) 'negative)
  (check-equal? (walk '(1 (2 3) 4)) '(1 2 3 4)))
