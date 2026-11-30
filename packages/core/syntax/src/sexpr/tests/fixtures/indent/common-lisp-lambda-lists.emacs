(defun make-thing (name &key
                          (alpha 1)
                          (beta 2)
                          (gamma 3)
                          (delta 4)
                          (epsilon 5)
                          (zeta 6))
  (list name alpha beta gamma delta epsilon zeta))

(defmacro with-thing ((var-name init-form
                                &key
                                (option-one nil)
                                (option-two nil)) &body
                                                    body)
  `(let ((,var-name ,init-form))
     ,@body))

(defmethod combine-the-things ((first-argument integer) (second-argument string)
                               &key
                                 (keyword-one 1)
                                 (keyword-two 2))
  (declare (ignore keyword-one))
  (list first-argument second-argument))

(define-modify-macro increment-by-two (&optional (delta-value-with-long-name 1)
                                         (second-delta-with-long-name 2))
  +)

(define-compiler-macro foo-compiler (&whole the-whole-form-argument
                                            x-argument-with-long-name
                                            y-argument-with-long-name)
  (declare (ignore the-whole-form-argument))
  `(bar ,x-argument-with-long-name))

(mapcar
 (lambda
     (first-parameter &optional
                        second-parameter-with-long-name
      &key
        third-parameter-name)
   (list first-parameter))
 items)

(defgeneric compute-area (shape &key
                                  precision
                                  units-of-measurement-with-long-name)
  (:method ((shape circle) &key precision units-of-measurement-with-long-name)
    (declare (ignore precision))
    (* pi 2)))

(deftype interval-with-a-long-name (lower-bound-with-long-name &optional
                                                                 upper-bound-with-long-name
                                                                 step-size-with-long-name)
  (list lower-bound-with-long-name))
