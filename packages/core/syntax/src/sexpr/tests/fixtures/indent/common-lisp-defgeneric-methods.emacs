(defgeneric compute-area (shape &key precision units)
  (:documentation
   "Compute the area of the given shape with a given precision and units.")
  (:method ((shape circle) &key precision units)
    (declare (ignore precision units))
    (* pi (expt (radius shape) 2))))

(defgeneric area (shape)
  (:documentation "Area.")
  (:method ((s circle)) (* pi (radius s))))

(defgeneric f (x)
  (:method-combination progn)
  (:method progn ((x integer)) (print x)))
