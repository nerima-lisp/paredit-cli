(for/list ([i (in-range alpha)] #:when (even? i))
  (* i
     beta
     gamma
     beta
     gamma
     beta
     gamma
     beta
     gamma
     beta
     gamma
     beta
     gamma))
