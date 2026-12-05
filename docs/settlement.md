# Settlement: a receipt becomes money

The relay does not just sign receipts; it submits them. After a session closes,
`relay_node::claim` builds a `ClaimRelay` transaction, signs it with the relay
identity and posts it to the node. The node debits the client and credits the
relay by the receipt amount.

## Measured

Live node, devnet relay, one HTTP request through the tunnel:

```
before  balance 1000000000000  nonce 1
        session closed up=75 down=937 amount=1000
after   balance 1000000001000  nonce 2
```

`claim submission failed` appears zero times in the node log. The 1000 unit
delta is the receipt amount, so the credit is the receipt and not a guess.

## What is still not settled

- A relay that is not registered is rejected: `relay is not registered`. The
  registration transaction exists (`register_relay` in `devnet.rs`) but there
  is no CLI subcommand for an operator to run it.
- The mobile client's receipts are not submitted; only the relay submits.
- Nothing reconciles a receipt the relay never claims. A client has no way to
  prove it paid if the relay drops the claim.
