(case (lists:keyfind first-long-argument-name-to-force-a-line-break
                     1
                     second-long-argument-name-to-force-a-line-break)
  ((tuple 'ok value)
   (process-the-value-with-a-long-function-name value)
   (log-the-result-with-another-long-name value))
  ((tuple 'error reason)
   (handle-the-error-with-a-long-function-name reason)
   (report-the-failure-with-another-long-name reason))
  (other other))

(case value-to-dispatch-on
  ('a
   (first-clause-body-form-with-long-name)
   (second-clause-body-form-with-long-name))
  (_
   (default-clause-body-form-with-long-name)
   (another-default-body-form-with-long-name)))

(receive
  ((tuple 'reply ref result)
   (when (== ref expected-reference-with-long-name))
   (handle-reply-with-a-long-name result)
   (acknowledge-with-a-long-name ref))
  ((tuple 'error ref reason) (handle-error-with-a-long-name reason)
   (acknowledge-with-a-long-name ref))
  (after 5000
    (handle-timeout-with-a-long-function-name)
    (cleanup-after-the-timeout-with-a-long-name)))

(receive
  ((tuple 'first message) (first-handler-with-a-long-name message)
   (second-handler-with-a-long-name message))
  ((tuple 'second message) (third-handler-with-a-long-name message)
   (fourth-handler-with-a-long-name message)))

(match-lambda
  (((tuple 'ok value)) (use-the-value-with-a-long-function-name value)
   (log-the-value-with-a-long-function-name value))
  (((tuple 'error reason)) (fail-with-a-long-function-name reason)
   (log-the-reason-with-a-long-function-name reason)))

(match-lambda
  (((tuple 'ok value)) (use-the-value-with-a-long-function-name value)
   (log-the-value-with-a-long-function-name value))
  (((tuple 'error reason)) (fail-with-a-long-function-name reason)
   (log-the-reason-with-a-long-function-name reason)))

(try
    (do-the-risky-operation-with-a-long-function-name first-argument
                                                      second-argument)
  (case ((tuple 'ok value) (use-the-value-with-a-long-function-name value)
         (log-the-value-with-a-long-name value))
    ((tuple 'error reason)
     (report-the-reason-with-a-long-function-name reason)
     (log-the-reason-with-a-long-name reason)))
  (catch
    ((tuple 'throw reason stack)
     (handle-the-throw-with-a-long-function-name reason)
     (log-the-stack-with-a-long-name stack))
    ((tuple type reason stack) (handle-the-other-with-a-long-function-name type)
     (log-the-stack-with-a-long-name stack)))
  (after (cleanup-the-resources-with-a-long-function-name)
    (log-the-cleanup-with-a-long-function-name)))

(cond
 ((== first-long-argument-name-to-force-a-line-break
      second-long-argument-name-to-force-a-line-break)
  (first-body-form-with-a-long-name)
  (second-body-form-with-a-long-name))
 ((> first-long-argument-name-to-force-a-line-break 10)
  (third-body-form-with-a-long-name))
 ('true
  (default-body-form-with-a-long-name)
  (another-default-body-form-with-a-long-name)))

(cond
 (first-test-with-a-long-name
  (first-body-form-with-a-long-name)
  (second-body-form-with-a-long-name))
 (second-test-with-a-long-name
  (third-body-form-with-a-long-name)
  (fourth-body-form-with-a-long-name)))
