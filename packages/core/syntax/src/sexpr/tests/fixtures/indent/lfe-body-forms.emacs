(when
  (> first-long-argument-name-to-force-a-line-break
     second-long-argument-name-to-force-a-line-break)
  (first-body-form-with-a-long-name)
  (second-body-form-with-a-long-name))

(if
    (> first-long-argument-name-to-force-a-line-break
       second-long-argument-name-to-force-a-line-break)
  (then-branch-with-a-long-function-name
   first-long-argument-name-to-force-a-line-break)
  (else-branch-with-a-long-function-name
   second-long-argument-name-to-force-a-line-break))

(catch
  (first-body-form-with-a-long-name
   first-long-argument-name-to-force-a-line-break)
  (second-body-form-with-a-long-name
   second-long-argument-name-to-force-a-line-break))

(progn
  (first-body-form-with-a-long-name
   first-long-argument-name-to-force-a-line-break)
  (second-body-form-with-a-long-name
   second-long-argument-name-to-force-a-line-break))

(begin
  (first-body-form-with-a-long-name
   first-long-argument-name-to-force-a-line-break)
  (second-body-form-with-a-long-name
   second-long-argument-name-to-force-a-line-break))

(prog1
    (first-value-form-with-a-long-name
     first-long-argument-name-to-force-a-line-break)
  (second-body-form-with-a-long-name
   second-long-argument-name-to-force-a-line-break)
  (third-body-form-with-a-long-name))

(prog2
    (first-form-with-a-long-name first-long-argument-name-to-force-a-line-break)
    (second-value-form-with-a-long-name
     second-long-argument-name-to-force-a-line-break)
  (third-body-form-with-a-long-name))

(: first-long-module-name-to-force-a-line-break
    second-long-function-name-to-force-a-line-break
  first-argument
  second-argument
  third-argument)

(call 'first-long-module-name-to-force-a-line-break
    'second-long-function-name-to-force-a-line-break
  first-argument
  second-argument
  third-argument)

(do ((i 0 (+ i 1)) (acc (list) (cons i acc)))
    ((> i first-long-limit-name-to-force-a-line-break) (reverse acc))
  (first-body-form-with-a-long-name i)
  (second-body-form-with-a-long-name acc))

(lc
    ((<- x (first-long-generator-name-to-force-a-line-break))
     (> x second-long-limit-name-to-force-a-line-break))
  (transform-the-element-with-a-long-name x))

(list-comp
    ((<- x (first-long-generator-name-to-force-a-line-break))
     (> x second-long-limit-name-to-force-a-line-break))
  (transform-the-element-with-a-long-name x))

(bc ((<- (x (size 8)) (first-long-generator-name-to-force-a-line-break)))
  (transform-the-element-with-a-long-name x))

(binary-comp
    ((<- (x (size 8)) (first-long-generator-name-to-force-a-line-break)))
  (transform-the-element-with-a-long-name x))

(maybe
  (<- (tuple 'ok first) (first-long-computation-name-to-force-a-line-break))
  (<- (tuple 'ok second)
      (second-long-computation-name-to-force-a-line-break first))
  (tuple 'ok (+ first second)))

(eval-when-compile
  (first-compile-time-form-with-a-long-name first-long-argument-name)
  (second-compile-time-form-with-a-long-name second-long-argument-name))

(let ((first-binding-with-a-long-name (first-value-function-with-a-long-name 1))
      (second-binding-with-a-long-name
       (second-value-function-with-a-long-name 2)))
  (first-body-form-with-a-long-name first-binding-with-a-long-name)
  (second-body-form-with-a-long-name second-binding-with-a-long-name))

(let* ((first-binding-with-a-long-name
        (first-value-function-with-a-long-name 1))
       (second-binding-with-a-long-name
        (second-value-function-with-a-long-name 2)))
  (first-body-form-with-a-long-name first-binding-with-a-long-name)
  (second-body-form-with-a-long-name second-binding-with-a-long-name))

(lambda
    (first-argument-with-a-long-name second-argument-with-a-long-name
                                     third-argument-with-a-long-name)
  (first-body-form-with-a-long-name first-argument-with-a-long-name)
  (second-body-form-with-a-long-name second-argument-with-a-long-name))

(funcall first-function-with-a-long-name
         first-long-argument-name-to-force-a-line-break
         second-long-argument-name-to-force-a-line-break
         third-long-argument-name)
