(for/list
 ([a (in-list accounts-with-a-very-long-name-to-force-a-break-here-please-ok)])
  (format "~a:~a" (account-id a) (account-balance a)))
