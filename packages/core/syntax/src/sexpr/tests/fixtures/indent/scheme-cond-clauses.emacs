(cond
 ((negative? x) 'negative)
 ((zero? x) 'zero)
 (else (display "something fairly long to force break")))
