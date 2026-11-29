(match x
  [(list a b) (+ a b)]
  [(? string? s) (string-length s)]
  [_ (error 'matcher "unknown ~a" x)])
