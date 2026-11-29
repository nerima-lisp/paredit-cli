(syntax-rules ()
  ((_ condition body ...)
   (if condition
       #f
       (begin body ... body ... body ... body ...))))
