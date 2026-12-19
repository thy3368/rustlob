# app/

Binary application services.

## STRUCTURE

```
app/
├── pingora_gateway/     # API gateway
├── xdp_libbpf/         # XDP network acceleration (eBPF)
└── client/              # Client examples
```

## WHERE TO LOOK

| Task | Location |
|------|----------|
| Gateway | `app/pingora_gateway/` |
| Network acceleration | `app/xdp_libbpf/` |

## CONVENTIONS

- Same as root
- Each has `main.rs` entry point

## ANTI-PATTERNS

- Same as root

## NOTES

- Uses custom XDP for network acceleration
