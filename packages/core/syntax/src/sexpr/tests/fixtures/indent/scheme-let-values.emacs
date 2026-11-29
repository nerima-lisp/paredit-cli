(let-values (((q r) (floor/ 17 5)) ((a b) (values 1 2)))
  (list q r a b (some-long-procedure-call q r a b)))
