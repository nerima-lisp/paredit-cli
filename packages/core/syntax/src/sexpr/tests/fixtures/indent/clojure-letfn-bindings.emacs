(letfn [(f [k]
          (if (zero? k)
            true
            (g (dec k)))) (g [k]
                            (if (zero? k)
                              false
                              (f (dec k))))]
  (f 1))
