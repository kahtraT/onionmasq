package main

import (
	"fmt"
	"net"
	"strconv"
	"strings"
	"syscall"

	pt "gitlab.torproject.org/tpo/anti-censorship/pluggable-transports/goptlib"
	"gitlab.torproject.org/tpo/anti-censorship/pluggable-transports/lyrebird/common/socks5"
	sf "gitlab.torproject.org/tpo/anti-censorship/pluggable-transports/snowflake/v2/client/lib"
	"gitlab.torproject.org/tpo/anti-censorship/pluggable-transports/snowflake/v2/common/event"
)

func snowflakeAcceptLoop(ln net.Listener) error {
	defer ln.Close()
	for {
		conn, err := ln.Accept()
		if err != nil {
			if e, ok := err.(net.Error); ok && !e.Timeout() {
				return err
			}
			continue
		}
		go handleSnowflakeConn(conn)
	}
}

func parseSnowflakeArgs(args pt.Args) (*sf.ClientConfig, error) {
	// Check to see if our command line options are overriden by SOCKS options
	var config sf.ClientConfig
	if arg, ok := args.Get("ampcache"); ok {
		config.AmpCacheURL = arg
	}
	if arg, ok := args.Get("sqsqueue"); ok {
		config.SQSQueueURL = arg
	}
	if arg, ok := args.Get("sqsakid"); ok {
		config.SQSAccessKeyID = arg
	}
	if arg, ok := args.Get("sqsskey"); ok {
		config.SQSSecretKey = arg
	}
	if arg, ok := args.Get("fronts"); ok {
		if arg != "" {
			config.FrontDomains = strings.Split(strings.TrimSpace(arg), ",")
		}
	} else if arg, ok := args.Get("front"); ok {
		config.FrontDomains = strings.Split(strings.TrimSpace(arg), ",")
	}
	if arg, ok := args.Get("ice"); ok {
		config.ICEAddresses = strings.Split(strings.TrimSpace(arg), ",")
	}
	if arg, ok := args.Get("max"); ok {
		max, err := strconv.Atoi(arg)
		if err != nil {
			return nil, fmt.Errorf("invalid SOCKS arg: max=%s", arg)
		}
		config.Max = max
	}
	if arg, ok := args.Get("url"); ok {
		config.BrokerURL = arg
	}
	if arg, ok := args.Get("utls-nosni"); ok {
		switch strings.ToLower(arg) {
		case "true":
			fallthrough
		case "yes":
			config.UTLSRemoveSNI = true
		}
	}
	if arg, ok := args.Get("utls-imitate"); ok {
		config.UTLSClientID = arg
	}
	if arg, ok := args.Get("fingerprint"); ok {
		config.BridgeFingerprint = arg
	}
	return &config, nil
}

type SnowflakeLogForwarder struct{}

func (s SnowflakeLogForwarder) OnNewSnowflakeEvent(e event.SnowflakeEvent) {
	Log(levelInfo, "snowflake - %s", e.String())
}

// Accept local SOCKS connections and connect to a Snowflake connection
func handleSnowflakeConn(conn net.Conn) {
	defer conn.Close()

	Log(levelDebug, "new snowflake connection")

	// Read the client's SOCKS handshake.
	socksReq, err := socks5.Handshake(conn)
	if err != nil {
		Log(levelError, "snowflake - client failed socks handshake: %s", err)
		return
	}

	config, err := parseSnowflakeArgs(socksReq.Args)
	if err != nil {
		Log(levelError, "snowflake - invalid arguments: %s", err)
		_ = socksReq.Reply(socks5.ReplyGeneralFailure)
		return
	}

	config.ProtectFn = func(c syscall.RawConn) {
		c.Control(func(fd uintptr) {
			Log(levelDebug, "snowflake - calling protect on fd %v", fd)
			protect(int(fd))
		})
	}

	transport, err := sf.NewSnowflakeClient(*config)
	if err != nil {
		Log(levelError, "snowflake - failed to make client: %s", ElideError(err))
		_ = socksReq.Reply(socks5.ReplyGeneralFailure)
		return
	}

	transport.AddSnowflakeEventListener(SnowflakeLogForwarder{})

	Log(levelDebug, "snowflake - dialing")
	sconn, err := transport.Dial()
	if err != nil {
		Log(levelError, "snowflake - failed to dial: %s", ElideError(err))
		_ = socksReq.Reply(socks5.ReplyGeneralFailure)
		return
	}
	defer sconn.Close()

	err = socksReq.Reply(socks5.ReplySucceeded)
	if err != nil {
		Log(levelError, "snowflake - SOCKS reply failed: %s", ElideError(err))
		return
	}

	if err = copyLoop(conn, sconn); err != nil {
		Log(levelWarn, "snowflake - closed connection: %s", ElideError(err))
	} else {
		Log(levelInfo, "snowflake - closed connection")
	}
}
