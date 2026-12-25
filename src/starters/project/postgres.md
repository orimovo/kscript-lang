Start PostgreSQL first. This uses the password that is in `.env`:

```sh
set -a; . ./.env; set +a
POSTGRES_PASSWORD=$DATABASE_PASSWORD docker run -d --name {{slug}}-database \
  -p 127.0.0.1:5432:5432 -v {{base}}:/var/lib/postgresql/data \
  -e POSTGRES_USER=app -e POSTGRES_DB={{base}} -e POSTGRES_PASSWORD postgres:17-alpine
```

