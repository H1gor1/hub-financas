#!/bin/sh
set -eu

case "$1" in
    api) local_ports=3002,3005:3008,13003 ;;
    playwright) local_ports=3000,13003 ;;
    *) exit 1 ;;
esac

# O DNS embutido do Docker sofre DNAT antes de chegar à tabela filter.
ipv4_rules() {
    printf '%s\n' '*filter' ':INPUT ACCEPT [0:0]' ':FORWARD DROP [0:0]' ':OUTPUT ACCEPT [0:0]'
    printf '%s\n' "-A OUTPUT -o lo -d 127.0.0.1 -p tcp -m multiport --dports $local_ports -j ACCEPT"
    if [ "$1" = playwright ]; then
        # O proxy SSRF embutido escuta em 127.0.0.1 numa porta efêmera.
        printf '%s\n' '-A OUTPUT -o lo -d 127.0.0.1 -p tcp --dport 49152:65535 -j ACCEPT'
    fi
    for protocol in udp tcp; do
        printf '%s\n' "-A OUTPUT -o lo -d 127.0.0.11 -p $protocol -m conntrack --ctorigdstport 53 -j ACCEPT"
    done
    printf '%s\n' '-A OUTPUT -m conntrack --ctstate ESTABLISHED --ctdir REPLY -j ACCEPT'
    if [ "$1" = api ]; then
        printf '%s\n' \
            '-A OUTPUT -o eth0 -d 172.30.77.3 -p tcp --dport 3000 -j ACCEPT' \
            '-A OUTPUT -o eth0 -d 172.30.77.4 -p tcp --dport 5432 -j ACCEPT' \
            '-A OUTPUT -o eth0 -d 172.30.77.5 -p tcp --dport 5672 -j ACCEPT' \
            '-A OUTPUT -o eth0 -d 172.30.77.6 -p tcp --dport 6379 -j ACCEPT' \
            '-A OUTPUT -o eth0 -d 172.30.77.7 -p tcp --dport 8080 -j ACCEPT'
    fi
    for network in 0.0.0.0/8 10.0.0.0/8 100.64.0.0/10 127.0.0.0/8 169.254.0.0/16 172.16.0.0/12 192.168.0.0/16; do
        printf '%s\n' "-A OUTPUT -d $network -j REJECT"
    done
    printf '%s\n' COMMIT
}

ipv6_rules() {
    printf '%s\n' '*filter' ':INPUT ACCEPT [0:0]' ':FORWARD DROP [0:0]' ':OUTPUT DROP [0:0]'
    printf '%s\n' "-A OUTPUT -o lo -d ::1 -p tcp -m multiport --dports $local_ports -j ACCEPT"
    printf '%s\n' '-A OUTPUT -o lo -s ::1 -m conntrack --ctstate ESTABLISHED --ctdir REPLY -j ACCEPT'
    printf '%s\n' COMMIT
}

ipv6_rules | ip6tables-restore -w
ipv4_rules "$1" | iptables-restore -w

if [ "$1" = api ]; then
    trap 'exit 0' TERM INT
    until wg-quick up /etc/wireguard/wg0.conf; do sleep 10 & wait; done
fi

# O socket só existe no namespace depois que as regras foram aplicadas.
# O aplicativo pode esperar por ele mesmo num restart automático do Docker.
exec nc -lk -s 127.0.0.1 -p 13003 -e /bin/true
