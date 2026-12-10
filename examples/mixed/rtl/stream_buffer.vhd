library ieee;
use ieee.std_logic_1164.all;

--! Buffers a stream of bytes between a producer and a slower consumer.
--!
--! The storage is a SystemVerilog module, `sync_fifo`, instantiated like an
--! entity: vfl checks the generic and port maps against its parameters and ports.
--! @req BUF-1: A byte offered while `in_ready` is high is delivered once, in order.
entity stream_buffer is
    generic (
        DEPTH : positive := 16 --! Bytes buffered, a power of two
    );
    port (
        clk       : in  std_logic                   ; --! Clock
        rst       : in  std_logic                   ; --! Synchronous reset, active high
        in_data   : in  std_logic_vector(7 downto 0); --! Byte from the producer
        in_valid  : in  std_logic                   ; --! `in_data` is offered
        in_ready  : out std_logic                   ; --! The byte is taken this cycle
        out_data  : out std_logic_vector(7 downto 0); --! Byte for the consumer
        out_valid : out std_logic                   ; --! `out_data` is offered
        out_ready : in  std_logic                     --! The consumer takes the byte
    );
end entity stream_buffer;

architecture rtl of stream_buffer is

    signal full  : std_logic;
    signal empty : std_logic;
    signal write : std_logic;
    signal read  : std_logic;

begin

    in_ready  <= not full               ;
    out_valid <= not empty              ;
    write     <= in_valid and not full  ;
    read      <= out_ready and not empty;

    --! The bytes waiting for the consumer.
    --! @req BUF-2: Up to `DEPTH` bytes wait when the consumer is not ready.
    storage : entity work.sync_fifo
        generic map (
            WIDTH   => 8,
            DEPTH   => DEPTH
        )
        port map (
            clk     => clk,
            rst     => rst,
            wr_en   => write,
            wr_data => in_data,
            rd_en   => read,
            rd_data => out_data,
            empty   => empty,
            full    => full
        );

end architecture rtl;
