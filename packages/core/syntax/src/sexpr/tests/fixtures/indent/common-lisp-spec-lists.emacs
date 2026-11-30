(dolist
    (element-variable (compute-the-list-of-elements argument-one argument-two)
     result-form-here)
  (process-the-element element-variable))

(dolist
    (element-variable-with-a-very-long-name-that-breaks-the-line
      (compute-the-list-of-elements argument-one argument-two argument-three)
     result)
  (foo))

(dotimes
    (counter-variable
      (compute-the-count-of-elements argument-one argument-two argument-three)
     result-form)
  (foo counter-variable))

(defstruct
    (point (:constructor make-point (x y))
           (:copier nil)
           (:predicate point-p)
           (:conc-name pt-))
  x
  y)

(defstruct
    (a-structure-with-a-long-name
      (:constructor make-a-structure-with-a-long-name)
      (:copier nil))
  x
  y)

(defstruct
    (a-structure-with-a-name-that-is-extremely-long-and-does-not-fit
      (:constructor make-it)
      (:copier nil))
  x
  y)

(defclass point (shape)
  ((x :initarg :x))
  (:default-initargs :x 0 :y 0 :some-other-argument-with-a-long-name 100))
