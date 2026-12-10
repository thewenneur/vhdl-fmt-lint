library ieee;
use ieee.std_logic_1164.all;

--! Sends two bytes through the buffer and reads them back.
entity tb_stream_buffer is
end entity tb_stream_buffer;

architecture sim of tb_stream_buffer is

    signal clk       : std_logic                    := '0'  ;
    signal rst       : std_logic                    := '1'  ;
    signal in_data   : std_logic_vector(7 downto 0) := x"00";
    signal in_valid  : std_logic                    := '0'  ;
    signal in_ready  : std_logic                            ;
    signal out_data  : std_logic_vector(7 downto 0)         ;
    signal out_valid : std_logic                            ;
    signal out_ready : std_logic                    := '0'  ;

begin

    clk <= not clk after 5 ns;

    dut : entity work.stream_buffer
        generic map (
            DEPTH     => 4
        )
        port map (
            clk       => clk,
            rst       => rst,
            in_data   => in_data,
            in_valid  => in_valid,
            in_ready  => in_ready,
            out_data  => out_data,
            out_valid => out_valid,
            out_ready => out_ready
        );

    --! Writes two bytes, then reads them.
    --! @verifies BUF-1, FIFO-1: two bytes come out in the order they went in
    stimulus : process is
    begin
        wait until rising_edge(clk);
        rst       <= '0'  ;
        in_valid  <= '1'  ;
        in_data   <= x"A5";
        wait until rising_edge(clk);
        assert in_ready = '1' report "not ready after reset" severity failure;
        in_data   <= x"3C";
        wait until rising_edge(clk);
        in_valid  <= '0'  ;
        out_ready <= '1'  ;
        wait until rising_edge(clk);
        assert out_valid = '1' and out_data = x"A5" report "wrong first byte" severity failure;
        wait until rising_edge(clk);
        assert out_data = x"3C" report "wrong second byte" severity failure;
        wait;
    end process stimulus;

end architecture sim;
