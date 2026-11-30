(do ((i 0 (1+ i))
     (j 10 (1- j)))
    ((>= i j) (list i j))
  (print i)
  (print j))

(do* ((i 0 (1+ i))
      (j i (1+ j)))
     ((> j 3))
  (print j))

(do ((i 0 (1+ i)))
    ((> i 3))
  (print i)
 done
  (print i))

(prog ((a 1)
       (b 2))
 top
   (print a)
   (go top))

(prog (a)
   (print a)
 top
   (print a))

(tagbody
 top
   (print 1)
   (go top)
 next
   (foo)
   (bar))

(defun f (x)
  (tagbody
   top
     (print x)
     (when (foo)
       (go top))))

(do ((i 0 (1+ i))
     (sum 0 (+ sum i)))
    ((>= i limit)
     sum
     total)
  (incf total sum))
