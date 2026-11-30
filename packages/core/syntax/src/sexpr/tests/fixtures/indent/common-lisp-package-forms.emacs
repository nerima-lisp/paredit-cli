(asdf:defsystem :my-long-system-name
    :description "A long description of the system that goes past the margin of the line"
    :depends-on (:alexandria :serapeum
                             :bordeaux-threads
                             :cl-ppcre
                             :local-time
                             :trivial-gray-streams)
    :components ((:file "package") (:file "utilities") (:file "main")))

(defpackage :my-long-package-name
  (:use :common-lisp :alexandria :serapeum :bordeaux-threads)
  (:export #:function-one
           #:function-two
           #:function-three
           #:function-four
           #:function-five))

(asdf:defsystem :foo :depends-on (:a :b) :components ((:file "x") (:file "y")))

(defpackage :foo (:use :cl) (:export #:a #:b))
