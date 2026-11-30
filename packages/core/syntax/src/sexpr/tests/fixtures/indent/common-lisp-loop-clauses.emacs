(loop for i from 1 to 10
      when (evenp i)
      collect i
      and
      do (print i)
      else
      collect (- i)
      end
      finally (return 1))

(loop for x in xs
      if (foo x)
      do (print x) (bar x)
      else
      do (baz)
      end
      collect x into ys)

(loop (print 1) (print 2))

(loop with a = 1
      for i below 3
      do (progn
           (print i)
           (print a))
      collect i)

(loop for (a . b) in pairs
      unless (null a)
      collect b into bs
      finally (return (values a bs)))

(loop while (foo)
      do (bar) (baz))

(loop for element in some-long-list-name
      for index from 0
      when (and (evenp index) (plusp element))
      collect (* element index) into evens
      else
      collect element into others
      finally (return (values evens others)))

(loop for x in l
      if (foo x)
      collect x
      else
      if (bar x)
      collect (- x)
      end
      do (print x))
