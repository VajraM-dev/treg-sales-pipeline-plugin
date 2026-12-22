# Spotting duplicate registrations

Unapproved workshop material. The facilitator must run the exercise and approve sharing before offering it.

## Exercise

A service imports workshop registrations from two teams. A participant can join both teams. Within one team, an email address is unique after trimming whitespace and ignoring case. Return the first registration per team and address in input order. Reject blank addresses.

Review the following proposed change.

```python
def registrations(rows):
    return list({row["email"].lower(): row for row in rows}.values())
```

Try the following inputs in sequence.

| Team | Email | Seat |
|---|---|---|
| A | `Pat@example.test` | 1 |
| A | `pat@EXAMPLE.test` | 2 |
| B | `pat@example.test` | 3 |
| B | ` pat@example.test ` | 4 |

First write a failing test expecting seats 1 and 3. Then test a whitespace-only email separately. Ask which rule each test protects. Compare a patch that normalizes the key once, includes the team and preserves the first row with the original change. Confirm that input rows remain unchanged.

## 45-minute agenda

Spend 5 minutes agreeing the contract, 10 predicting the current output, 15 writing tests, 10 reviewing fixes and 5 choosing a review habit to try next week. Bring a Python interpreter and synthetic data.
