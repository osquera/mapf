# Deploying mapf.dev

The website runs on Cloudflare Pages. This guide puts the backend on a Linux server of
your own.

## Prerequisites

- An x86 server with Ubuntu 24.04 or newer, 2 cores and 8 GB of memory. The speed score
  counts instructions, so a faster CPU only shortens the queue
- SSH access
- A DNS record for `api.mapf.dev` that points to the server. In Cloudflare, set it to
  "DNS only". Otherwise the sign-in limits see Cloudflare's addresses instead of the
  users'

## Server Setup

### 1. Install Dependencies

```bash
# Connect to server
ssh user@your-server.com

# Update system
sudo apt update && sudo apt upgrade -y

# Install Docker, which includes Docker Compose
curl -fsSL https://get.docker.com -o get-docker.sh
sudo sh get-docker.sh
sudo usermod -aG docker $USER

# Logout and login for docker group to take effect
exit
ssh user@your-server.com
```

### 2. Create Application Directory

```bash
sudo mkdir -p /opt/mapf
sudo chown $USER:$USER /opt/mapf
cd /opt/mapf
```

### 3. Transfer Files

From your local machine:

```bash
# Build Docker image locally
task docker:build

# Save image to file
docker save mapf-server:latest | gzip > mapf-server.tar.gz

# Transfer to server
scp mapf-server.tar.gz user@your-server.com:/opt/mapf/
scp backend/docker-compose.yml user@your-server.com:/opt/mapf/
```

On the server:

```bash
cd /opt/mapf

# Load Docker image
docker load < mapf-server.tar.gz

# Create .env with a random database password. Never commit this file
cat > .env << EOF
POSTGRES_PASSWORD=$(openssl rand -hex 24)
CORS_ALLOWED_ORIGINS=https://mapf.dev
EOF
chmod 600 .env
```

### 4. Install gVisor

Solvers run in [gVisor](https://gvisor.dev), which keeps them away from the
server's Linux kernel. Compose refuses to start the runner without it. Install
`runsc` with [their instructions](https://gvisor.dev/docs/user_guide/install/), then
register it with Docker:

```bash
# The runner and the worker talk through a socket that the runner creates
sudo runsc install -- --host-uds=create
sudo systemctl restart docker

# Should print "Starting gVisor..."
docker run --rm --runtime=runsc --cap-add SYSLOG debian:bookworm-slim dmesg
```

Security fixes arrive through normal package updates (`apt upgrade`).

### 5. Create the Secret Maps

Submissions are also run on secret maps, to detect memorised answers. Create them once,
directly on the server:

```bash
cd /opt/mapf

# 10001 is the user inside the container
sudo install -d -o 10001 -g 10001 -m 700 secret-maps
docker run --rm --network none -e DATABASE_URL=postgres://unused \
  -v /opt/mapf/secret-maps:/secret-maps \
  mapf-server:latest /app/mapf-server generate-secret-maps /secret-maps
```

Keep a private backup, and never commit or share them.

### 6. Start Services

```bash
cd /opt/mapf

# Start PostgreSQL and backend
docker compose up -d

# Check logs
docker compose logs -f

# Verify health
curl http://localhost:3000/health
```

## Nginx Reverse Proxy (Recommended)

### 1. Install Nginx

```bash
sudo apt install nginx certbot python3-certbot-nginx
```

### 2. Configure Nginx

```bash
sudo nano /etc/nginx/sites-available/mapf-api
```

Add configuration:

```nginx
server {
    listen 80;
    server_name api.mapf.dev;  # Change to your domain

    # Solver uploads: MAX_WASM_SIZE_MB plus 4 MB for the map (nginx defaults to 1 MB)
    client_max_body_size 14m;

    location / {
        proxy_pass http://localhost:3000;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection 'upgrade';
        proxy_set_header Host $host;
        proxy_cache_bypass $http_upgrade;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        
        # Increase timeout for long-running solvers
        proxy_read_timeout 60s;
        proxy_connect_timeout 60s;
        proxy_send_timeout 60s;
    }
}
```

Enable site:

```bash
sudo ln -s /etc/nginx/sites-available/mapf-api /etc/nginx/sites-enabled/
sudo nginx -t
sudo systemctl reload nginx
```

### 3. Enable HTTPS

```bash
sudo certbot --nginx -d api.mapf.dev
```

## Firewall Configuration

```bash
# Allow SSH, HTTP, HTTPS
sudo ufw allow 22/tcp
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp

# Enable firewall
sudo ufw enable
```

## Systemd Service (Alternative to Docker Compose)

If you prefer running as a systemd service instead of Docker Compose:

```bash
sudo nano /etc/systemd/system/mapf-server.service
```

```ini
[Unit]
Description=mapf.dev backend
After=network.target postgresql.service

[Service]
Type=simple
User=mapf
Group=mapf
WorkingDirectory=/opt/mapf
Environment="DATABASE_URL=postgres://mapf:YOUR_PASSWORD@localhost/mapf_arena"
# Copy maps/mapf-map from the repo here
Environment="MAPS_DIR=/opt/mapf/maps"
Environment="SERVER_PORT=3000"
Environment="RUST_LOG=info,mapf_server=debug"
ExecStart=/opt/mapf/mapf-server serve
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
```

This setup doesn't use gVisor, so prefer Docker Compose if anyone can upload
solvers.

Uploaded solvers are handled by two more services: a worker, which knows the
secrets, and a runner, which executes the solvers and must know none.

Create `/etc/systemd/system/mapf-worker.service` as a copy of the file above, with
these changes under `[Service]`:

```ini
ExecStart=/opt/mapf/mapf-server worker
# Created once with: mapf-server generate-secret-maps /opt/mapf/secret-maps
Environment="SECRET_MAPS_DIR=/opt/mapf/secret-maps"
Environment="RUNNER_SOCKET=/run/mapf-runner/runner.sock"
MemoryMax=2G
```

Keep secrets readable only by the `mapf` user, and create a user for the runner:

```bash
sudo chown -R mapf:mapf /opt/mapf/secret-maps && sudo chmod 700 /opt/mapf/secret-maps
sudo chmod 600 /etc/systemd/system/mapf-server.service /etc/systemd/system/mapf-worker.service
sudo useradd --system --shell /usr/sbin/nologin mapf-runner
sudo nano /etc/systemd/system/mapf-runner.service
```

```ini
[Unit]
Description=mapf.dev solver runner

[Service]
User=mapf-runner
Group=mapf-runner
ExecStart=/opt/mapf/mapf-server runner
Environment="RUNNER_SOCKET=/run/mapf-runner/runner.sock"
RuntimeDirectory=mapf-runner
Restart=always
RestartSec=5

# Never give it a network, passwords or secret maps
PrivateNetwork=yes
RestrictAddressFamilies=AF_UNIX
InaccessiblePaths=-/opt/mapf/secret-maps -/opt/mapf/.env
ProtectSystem=strict
ProtectHome=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectProc=invisible
NoNewPrivileges=yes
CapabilityBoundingSet=

# At most one core. To reserve a specific one, use e.g. AllowedCPUs=1
CPUQuota=100%
MemoryMax=2G
MemorySwapMax=0
TasksMax=256
# If a solver uses too much memory, stop only that solver
OOMPolicy=continue

[Install]
WantedBy=multi-user.target
```

It is best to run the worker and the runner on a machine of their own, so that not
even a hole in the Linux kernel leads to the website. The worker then connects to
this server's database over a private network.

Enable and start:

```bash
sudo systemctl daemon-reload
sudo systemctl enable --now mapf-server mapf-runner mapf-worker
sudo systemctl status mapf-server mapf-runner mapf-worker
```

## Monitoring

### Check Logs

```bash
# Docker Compose
docker compose logs -f backend

# Systemd
sudo journalctl -u mapf-server -f
```

### Database Backup

```bash
# Backup
docker compose exec -T postgres pg_dump -U mapf mapf_arena > backup.sql

# Restore
docker compose exec -T postgres psql -U mapf mapf_arena < backup.sql
```

## Updating

```bash
cd /opt/mapf

# After copying the new mapf-server.tar.gz here, as in "Transfer Files"
docker load < mapf-server.tar.gz

# Restart what changed
docker compose up -d

# Check logs
docker compose logs -f
```

## Signing in

Users sign in with GitHub, ORCID or a link we email them. Set up at least one. What
isn't set up is just not offered. GitHub accounts and ORCID iDs are shown on the
leaderboard.

- **GitHub**: under Settings > Developer settings > OAuth apps, register an app with
  the callback URL `https://mapf.dev/account`. Then generate a client secret.
- **ORCID**: sign in at [orcid.org](https://orcid.org), open Developer Tools in the menu
  under your name, and register for public API credentials with the redirect URI
  `https://mapf.dev/account`. They are personal, free, and only for
  [non-commercial use](https://info.orcid.org/public-client-terms-of-service/).

- **Email**: sign up with a service that sends email over SMTP, such as Resend or
  Postmark, and add the DNS records it gives you for `mapf.dev`. Without them, the emails
  end up in spam. Special characters in the password have to be percent-encoded.

Add the results to `.env`, and restart the backend:

```env
SITE_URL=https://mapf.dev
GITHUB_CLIENT_ID=...
GITHUB_CLIENT_SECRET=...
ORCID_CLIENT_ID=...
ORCID_CLIENT_SECRET=...
SMTP_URL=smtps://user:password@smtp.example.com:465
MAIL_FROM=mapf.dev <login@mapf.dev>
```

The website and the API have to share a domain, like `mapf.dev` and `api.mapf.dev`.
Otherwise browsers don't send the session cookie.

Users have to come back to the address they started from, so redirect
`www.mapf.dev` to `mapf.dev` if you use both.

## Frontend Configuration

In the settings of the Cloudflare Pages project, add this variable for production, and
deploy again:

```env
VITE_BACKEND_URL=https://api.mapf.dev
```

## Security Checklist

- [x] Random PostgreSQL password in `.env`, readable only by you
- [x] Enable firewall (ufw)
- [x] Set up HTTPS with certbot
- [x] Configure CORS for your domain only
- [x] Use strong API keys for submissions
- [x] Keep Docker images updated
- [x] Regular database backups
- [x] Monitor logs for suspicious activity

## Troubleshooting

### Backend not starting

```bash
# Check logs
docker compose logs backend

# Check database connection
curl http://localhost:3000/health
```

### Database connection errors

```bash
# Check PostgreSQL is running
docker compose ps

# Test connection
docker compose exec postgres psql -U mapf -d mapf_arena -c "SELECT 1;"
```

### High memory usage

```bash
# Check container stats
docker stats

# Adjust solver limits in docker-compose.yml
# Reduce SOLVER_INSTRUCTION_LIMIT or SOLVER_TIMEOUT_SECS
```

## Performance Tuning

### PostgreSQL

Edit `backend/docker-compose.yml` and add under `postgres` service:

```yaml
command:
  - postgres
  - -c
  - shared_buffers=256MB
  - -c
  - effective_cache_size=1GB
  - -c
  - maintenance_work_mem=128MB
```

### Backend

Adjust limits under `environment` in `docker-compose.yml`:

```yaml
# Reduce if memory constrained
SOLVER_INSTRUCTION_LIMIT: 5000000000

# Reduce timeout for faster feedback
SOLVER_TIMEOUT_SECS: 15

# Limit WASM size
MAX_WASM_SIZE_MB: 5
```

## Support

For issues, check:
- Backend logs: `docker compose logs -f`
- Database logs: `docker compose logs postgres`
- Nginx logs: `/var/log/nginx/error.log`

Report bugs at: https://github.com/osquera/mapf/issues
