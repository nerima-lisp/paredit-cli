(flet ((defhelper (x)
         (a)
         (b)))
  (body))

(flet ((helper (x)
               (a)
               (b)))
  (body))

(macrolet ((defhelper (x)
             (a)
             (b)))
  (body))

(flet ((default-handler (x)
         (a)
         (b)))
  (body))

(fletrec
    ((defhelper (x)
       (wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww)
       (xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx)))
  (body))

(fletrec
    ((helper (x)
             (wwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwwww)
             (xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx)))
  (body))

(flet ((case (x)
         (a)
         (b)))
  (body))

(flet ((defhelper (x)
         (a)
         (b))
       (helper (y)
               (c)
               (d)))
  (body))
