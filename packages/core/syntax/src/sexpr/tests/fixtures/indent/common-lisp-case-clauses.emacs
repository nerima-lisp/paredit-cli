(case x
  ((a b)
   (print 1)
   (print 2))
  (otherwise
   (foo)
   2))

(ecase y
  (:a
   (print 1)
   (print 2))
  ((:b :c)
   (foo)
   (bar)))

(typecase z
  (integer
   (print 1)
   (print 2))
  (t
   (foo)
   2))

(cond
  ((a)
   (print x)
   x)
  (t
   (let ((a 1))
     a)))

(defun f (x)
  (cond
    ((> y 1)
     (print y)
     y)
    ((null y)
     (foo)
     (bar))
    (t (foo))))
